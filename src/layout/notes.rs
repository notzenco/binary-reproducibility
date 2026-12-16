//! Find a unique GNU descriptor by its note header, never by a section name.
use super::{Region, Slot};
use crate::input::Source;
use object::{
    LittleEndian as Le, elf,
    read::{
        ReadRef,
        elf::{NoteIterator, ProgramHeader, SectionHeader},
    },
};
use std::ops::Range;

const INVALID: &str = "Invalid ELF note bounds, record or alignment.";
const LIMIT: &str = "ELF notes exceed 1 MiB, 4096 records or 256 bytes per build ID.";

pub(super) fn identifier(
    data: &Source,
    sh: &[elf::SectionHeader64<Le>],
    ph: &[elf::ProgramHeader64<Le>],
    regions: &[Region],
) -> Slot {
    scan(data, sh, ph, regions).unwrap_or_else(Slot::Invalid)
}

fn scan(
    data: &Source,
    sh: &[elf::SectionHeader64<Le>],
    ph: &[elf::ProgramHeader64<Le>],
    regions: &[Region],
) -> Result<Slot, &'static str> {
    let mut result = Slot::Absent;
    let mut budget = 1024 * 1024u64;
    let mut records = 0;
    let mut note_sections: Vec<Range<usize>> = Vec::new();
    let sections = sh
        .iter()
        .filter(|s| s.sh_type(Le) == elf::SHT_NOTE)
        .map(|s| {
            (
                s.sh_offset(Le),
                s.sh_size(Le),
                s.sh_addralign(Le),
                "SHT_NOTE",
            )
        });
    let segments = ph
        .iter()
        .filter(|p| p.p_type(Le) == elf::PT_NOTE)
        .map(|p| (p.p_offset(Le), p.p_filesz(Le), p.p_align(Le), "PT_NOTE"));
    for (start, size, align, source) in sections.chain(segments) {
        if size == 0 {
            continue;
        }
        budget = budget.checked_sub(size).ok_or(LIMIT)?;
        let bytes = data.read_bytes_at(start, size).map_err(|_| INVALID)?;
        let storage = start as usize..start as usize + bytes.len();
        if source == "SHT_NOTE" {
            note_sections.push(storage.clone());
        } else if regions.iter().any(|r| {
            r.span.start < storage.end
                && storage.start < r.span.end
                && !note_sections.contains(&r.span)
        }) {
            return Err("ELF note segment overlaps a header or a non-note section.");
        }
        let notes =
            NoteIterator::<elf::FileHeader64<Le>>::new(Le, align, bytes).map_err(|_| INVALID)?;
        for note in notes {
            records += 1;
            if records > 4096 {
                return Err(LIMIT);
            }
            let note = note.map_err(|_| INVALID)?;
            if note.n_type(Le) != elf::NT_GNU_BUILD_ID || note.name_bytes() != b"GNU\0" {
                continue;
            }
            let desc = note.desc();
            if desc.is_empty() {
                return Err(INVALID);
            }
            if desc.len() > 256 {
                return Err(LIMIT);
            }
            // The iterator borrows this exact slice, including aligned padding before desc.
            let offset = storage.start + (desc.as_ptr() as usize - bytes.as_ptr() as usize);
            result.record(offset..offset + desc.len(), source);
        }
    }
    Ok(result)
}
