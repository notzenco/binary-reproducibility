use super::{Metadata, Region, notes, partition, safe_name};
use object::{
    LittleEndian as Le, elf,
    read::elf::{FileHeader, SectionHeader},
};
use std::collections::BTreeSet;

const INVALID: &str = "Invalid or incomplete ELF64 layout. Raw comparison only.";
const LIMIT: &str = "ELF exceeds 512 sections, 4096 program headers or 256 bytes per section name. Raw comparison only.";

pub(super) fn regions(
    data: &crate::input::Source<'_>,
    linker: &mut Metadata,
) -> Result<Vec<Region>, &'static str> {
    let file = elf::FileHeader64::<Le>::parse(data).map_err(|_| INVALID)?;
    if !file.is_little_endian() {
        return Err("Only little-endian ELF64 layouts are supported. Raw comparison only.");
    }
    if file.e_ehsize(Le) != 64 || file.e_version(Le) != 1 {
        return Err(INVALID);
    }
    linker.linked = matches!(file.e_type(Le), elf::ET_EXEC | elf::ET_DYN);
    let mut regions = vec![Region::other("ELF header", 0..64)];
    let ph = file.program_headers(Le, data).map_err(|_| INVALID)?;
    let sh = file.section_headers(Le, data).map_err(|_| INVALID)?;
    if ph.len() > 4096 || sh.len() > 512 {
        return Err(LIMIT);
    }
    if ph.len() != file.phnum(Le, data).map_err(|_| INVALID)? as usize {
        return Err(INVALID);
    }
    if !ph.is_empty() {
        let start = file.e_phoff(Le) as usize;
        regions.push(Region::other(
            "program headers",
            start..start + size_of_val(ph),
        ));
    }
    if sh.is_empty()
        && linker.linked
        && !ph.is_empty()
        && file.e_shoff(Le) == 0
        && file.e_shnum(Le) == 0
        && file.e_shstrndx(Le) == elf::SHN_UNDEF
    {
        linker.identifier = notes::identifier(data, sh, ph, &regions);
        return partition(regions, data.len(), INVALID);
    }
    if sh.is_empty() {
        return Err("ELF section headers unavailable. Raw comparison only.");
    }
    if sh[0].sh_type(Le) != elf::SHT_NULL {
        return Err(INVALID);
    }
    let start = file.e_shoff(Le) as usize;
    regions.push(Region::other(
        "section headers",
        start..start + size_of_val(sh),
    ));
    let table = sh
        .get(file.shstrndx(Le, data).map_err(|_| INVALID)? as usize)
        .ok_or(INVALID)?;
    if table.sh_type(Le) != elf::SHT_STRTAB {
        return Err(INVALID);
    }
    let strings = table.data(Le, data).map_err(|_| INVALID)?;
    let mut names = BTreeSet::new();
    for section in sh.iter().skip(1) {
        if section.sh_type(Le) == elf::SHT_NULL {
            continue;
        }
        let Some((start, len)) = section.file_range(Le) else {
            continue;
        };
        if len == 0 {
            continue;
        }
        let end = start
            .checked_add(len)
            .filter(|&end| end <= data.len() as u64)
            .ok_or(INVALID)?;
        let tail = strings.get(section.sh_name(Le) as usize..).ok_or(INVALID)?;
        let len = tail
            .iter()
            .take(257)
            .position(|&c| c == 0)
            .ok_or(if tail.len() > 256 { LIMIT } else { INVALID })?;
        let name = safe_name(&tail[..len]).map_err(|_| INVALID)?;
        if name.is_empty() || name.contains(['/', '\\']) || !names.insert(name) {
            return Err("Ambiguous or unsupported ELF section names. Raw comparison only.");
        }
        regions.push(Region {
            name: name.into(),
            span: start as usize..end as usize,
            section: true,
            executable: section.sh_flags(Le).contains(elf::SHF_EXECINSTR),
            relocations: (0, 0),
        });
    }
    linker.identifier = notes::identifier(data, sh, ph, &regions);
    partition(regions, data.len(), INVALID)
}
