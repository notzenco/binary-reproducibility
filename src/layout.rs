//! Partition file offsets, including the bytes outside sections.
mod elf;
use crate::input::Source;
use object::{
    Endianness,
    macho::MachHeader64,
    read::ReadRef,
    read::macho::{MachHeader, Section, Segment},
};
use std::{collections::BTreeSet, ops::Range};

pub(crate) struct Region {
    pub name: String,
    pub span: Range<usize>,
    pub section: bool,
    pub executable: bool,
    pub relocations: (usize, usize),
}

impl Region {
    fn other(name: &str, span: Range<usize>) -> Self {
        Self {
            name: name.into(),
            span,
            section: false,
            executable: false,
            relocations: (0, 0),
        }
    }
}

pub(crate) struct Layout {
    pub format: &'static str,
    pub regions: Vec<Region>,
    pub warning: Option<&'static str>,
}

impl Layout {
    pub fn read(data: &Source<'_>) -> Self {
        let (format, result) = if data.read_bytes_at(0, 4) == Ok(b"\x7fELF") {
            ("ELF 64", elf::regions(data))
        } else {
            ("Mach-O 64", macho(data))
        };
        match result {
            Ok(regions) => Self {
                format,
                regions,
                warning: None,
            },
            Err(reason) => Self {
                format: "raw",
                regions: vec![Region::other("raw", 0..data.len())],
                warning: Some(reason),
            },
        }
    }

    pub fn sections(&self) -> impl Iterator<Item = &Region> {
        self.regions.iter().filter(|r| r.section)
    }

    pub fn at(&self, offset: usize) -> Option<&Region> {
        self.regions
            .get(self.regions.partition_point(|r| r.span.end <= offset))
    }
}

const INVALID: &str = "Invalid or truncated Mach-O layout. Raw comparison only.";
const LIMIT: &str = "Mach-O exceeds 256 sections or 4096 load commands. Raw comparison only.";

fn macho(data: &Source<'_>) -> Result<Vec<Region>, &'static str> {
    if !matches!(
        data.read_bytes_at(0, 4).ok(),
        Some([0xcf, 0xfa, 0xed, 0xfe] | [0xfe, 0xed, 0xfa, 0xcf])
    ) {
        return Err("Unsupported format. Expected thin 64-bit Mach-O or little-endian ELF64.");
    }
    let header = MachHeader64::<Endianness>::parse(data, 0).map_err(|_| INVALID)?;
    let endian = header.endian().map_err(|_| INVALID)?;
    if header.ncmds(endian) > 4096 {
        return Err(LIMIT);
    }
    let mut commands = header.load_commands(endian, data, 0).map_err(|_| INVALID)?;
    let mut sections = Vec::new();
    let mut names = BTreeSet::new();
    let mut command_end = size_of_val(header);
    let mut count = 0;
    while let Some(command) = commands.next().map_err(|_| INVALID)? {
        command_end += command.cmdsize() as usize;
        let Some((segment, table)) = command.segment_64().map_err(|_| INVALID)? else {
            continue;
        };
        let entries = segment.sections(endian, table).map_err(|_| INVALID)?;
        count += entries.len();
        if count > 256 {
            return Err(LIMIT);
        }
        for entry in entries {
            let Some(len) = entry.file_size(endian) else {
                continue;
            };
            if len == 0 {
                continue;
            }
            let offset = entry.offset(endian) as usize;
            let end = offset
                .checked_add(usize::try_from(len).map_err(|_| INVALID)?)
                .filter(|&end| end <= data.len())
                .ok_or(INVALID)?;
            let segment = safe_name(entry.segment_name())?;
            let section = safe_name(entry.name())?;
            let name = format!("{segment},{section}");
            if !names.insert(name.clone()) {
                return Err("Ambiguous duplicate Mach-O section names. Raw comparison only.");
            }
            sections.push(Region {
                name,
                span: offset..end,
                section: true,
                executable: (segment == "__TEXT" && section == "__text")
                    || entry.flags(endian).intersects(
                        object::macho::S_ATTR_PURE_INSTRUCTIONS
                            | object::macho::S_ATTR_SOME_INSTRUCTIONS,
                    ),
                relocations: (entry.reloff(endian) as usize, entry.nreloc(endian) as usize),
            });
        }
    }
    if command_end != size_of_val(header) + header.sizeofcmds(endian) as usize {
        return Err(INVALID);
    }
    sections.push(Region::other("header / commands", 0..command_end));
    partition(sections, data.len(), INVALID)
}

fn partition(
    mut sections: Vec<Region>,
    len: usize,
    invalid: &'static str,
) -> Result<Vec<Region>, &'static str> {
    sections.sort_by_key(|s| s.span.start);
    let mut regions = Vec::new();
    let mut cursor = 0;
    for section in sections {
        if section.span.start < cursor || section.span.end > len {
            return Err(invalid);
        }
        if cursor < section.span.start {
            regions.push(Region::other("gap / padding", cursor..section.span.start));
        }
        cursor = section.span.end;
        regions.push(section);
    }
    if cursor < len {
        regions.push(Region::other("trailing / link data", cursor..len));
    }
    Ok(regions)
}

fn safe_name(bytes: &[u8]) -> Result<&str, &'static str> {
    // Keep the composite name unambiguous and control codes out of the terminal.
    if bytes.iter().any(|&b| !b.is_ascii_graphic() || b == b',') {
        return Err("Nonstandard Mach-O names. Raw comparison only.");
    }
    std::str::from_utf8(bytes).map_err(|_| INVALID)
}
