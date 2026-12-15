//! ELF relocatable objects can store a string offset in a RELA addend
//! while the corresponding DWARF field contains only zero bytes.
use super::{INFO, INVALID, Image, LIMIT, MAX_FIELDS, Result};
use object::{
    LittleEndian as Le, elf,
    read::elf::{FileHeader, SectionHeader, Sym},
};
use std::{collections::BTreeMap, ops::Range};

const BAD: &str = "Unsupported or invalid ELF debug relocation";

struct Entry {
    end: usize,
    target: Option<&'static str>,
    offset: i64,
    addend: Range<usize>,
}

#[derive(Default)]
pub(super) struct Relocations(BTreeMap<usize, Entry>);

impl Relocations {
    pub fn read(image: &Image<'_>) -> Result<Self> {
        let mut entries = BTreeMap::new();
        if !image.is_elf() {
            return Ok(Self::default());
        }
        let header = elf::FileHeader64::<Le>::parse(image.data).map_err(|_| INVALID)?;
        let sections = header
            .section_headers(Le, image.data)
            .map_err(|_| INVALID)?;
        let information = image.region(INFO).ok_or(INVALID)?;
        let mut targets = BTreeMap::new();
        let mut info_idx = None;
        for (index, section) in sections.iter().enumerate() {
            let Some((at, size)) = section.file_range(Le) else {
                continue;
            };
            if size == 0 || section.sh_type(Le) == elf::SHT_NULL {
                continue;
            }
            let region = image.layout.at(at as usize).ok_or(INVALID)?;
            if region.name.starts_with(".debug_")
                && section.sh_flags(Le).contains(elf::SHF_COMPRESSED)
            {
                return Err("Compressed ELF debug sections are unsupported");
            }
            match region.name.as_str() {
                ".debug_info" => info_idx = Some(index),
                ".debug_str" => {
                    targets.insert(index, ".debug_str");
                }
                ".debug_line_str" => {
                    targets.insert(index, ".debug_line_str");
                }
                ".debug_abbrev" => {
                    targets.insert(index, ".debug_abbrev");
                }
                _ => (),
            }
        }
        let idx = info_idx.ok_or(INVALID)?;
        for section in sections {
            let kind = section.sh_type(Le);
            let applies = section.sh_info(Le) as usize == idx;
            let named = image
                .layout
                .at(section.sh_offset(Le) as usize)
                .is_some_and(|r| {
                    matches!(r.name.as_str(), ".rela.debug_info" | ".rel.debug_info")
                        && section.sh_size(Le) > 0
                        && kind != elf::SHT_NOBITS
                });
            if named && (!applies || kind != elf::SHT_RELA) {
                return Err(BAD);
            }
            if !applies || !matches!(kind, elf::SHT_RELA | elf::SHT_REL) {
                continue;
            }
            if header.e_type(Le) != elf::ET_REL
                || kind != elf::SHT_RELA
                || section.sh_entsize(Le) != 24
                || section.sh_size(Le) % 24 != 0
            {
                return Err(BAD);
            }
            let sym = sections.get(section.sh_link(Le) as usize).ok_or(BAD)?;
            if sym.sh_type(Le) != elf::SHT_SYMTAB
                || sym.sh_entsize(Le) != 24
                || sym.sh_size(Le) % 24 != 0
            {
                return Err(BAD);
            }
            let symbols = sym
                .data_as_array::<elf::Sym64<Le>, _>(Le, image.data)
                .map_err(|_| BAD)?;
            let records = section
                .data_as_array::<elf::Rela64<Le>, _>(Le, image.data)
                .map_err(|_| BAD)?;
            if entries.len() + records.len() > MAX_FIELDS {
                return Err(LIMIT);
            }
            for (i, record) in records.iter().enumerate() {
                let width = match (header.e_machine(Le), record.r_type(Le, false)) {
                    (elf::EM_X86_64, elf::R_X86_64_32)
                    | (elf::EM_AARCH64, elf::R_AARCH64_ABS32) => 4,
                    (elf::EM_X86_64, elf::R_X86_64_64)
                    | (elf::EM_AARCH64, elf::R_AARCH64_ABS64) => 8,
                    _ => return Err(BAD),
                };
                let symbol = symbols.get(record.r_sym(Le, false) as usize).ok_or(BAD)?;
                let index = symbol.st_shndx(Le).index().ok_or(BAD)? as usize;
                if index == 0 || index >= sections.len() {
                    return Err(BAD);
                }
                let target = targets.get(&index).copied();
                if target.is_some()
                    && (symbol.st_type() != elf::STT_SECTION || symbol.st_value(Le) != 0)
                {
                    return Err(BAD);
                }
                let start = usize::try_from(record.r_offset.get(Le)).map_err(|_| BAD)?;
                let end = start
                    .checked_add(width)
                    .filter(|&x| x <= information.span.len())
                    .ok_or(BAD)?;
                let at = section.sh_offset(Le) as usize + i * 24 + 16;
                let entry = Entry {
                    end,
                    target,
                    offset: record.r_addend.get(Le),
                    addend: at..at + 8,
                };
                if entries.insert(start, entry).is_some() {
                    return Err(BAD);
                }
            }
        }
        let mut previous = 0;
        for (&at, entry) in &entries {
            if at < previous {
                return Err(BAD);
            }
            previous = entry.end;
        }
        Ok(Self(entries))
    }

    pub fn resolve(
        &self,
        field: Range<usize>,
        target: &str,
        raw: usize,
    ) -> Result<(usize, Option<Range<usize>>)> {
        if let Some((&start, entry)) = self.0.range(..field.end).next_back()
            && entry.end > field.start
        {
            if start != field.start || entry.end != field.end || entry.target != Some(target) {
                return Err(BAD);
            }
            let offset = usize::try_from(entry.offset).map_err(|_| BAD)?;
            if field.len() == 4 && offset > u32::MAX as usize {
                return Err(BAD);
            }
            return Ok((offset, Some(entry.addend.clone())));
        }
        Ok((raw, None))
    }
}
