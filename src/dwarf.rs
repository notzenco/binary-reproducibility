//! Structural string evidence. No decoded strings are serialized.
mod apple;
mod elf;

use crate::input::Source;
use crate::{
    Finding, SectionDiff,
    layout::{Layout, Region},
};
use gimli::{AttributeValue, DebugAbbrev, DebugInfo, LittleEndian};
use object::read::ReadRef;
use serde::Serialize;
use std::{collections::BTreeMap, ops::Range};

const INFO: &str = "__DWARF,__debug_info";
const STR: &str = "__DWARF,__debug_str";
const LINE: &str = "__DWARF,__debug_line_str";
const LIMIT: &str = "DWARF analysis limit reached";
const INVALID: &str = "Invalid or incomplete DWARF";
const UNSUPPORTED: &str = "Unsupported DWARF string form or unit layout";
const MAX_FIELDS: usize = 65_536;
const MAX_STRING: usize = 16 * 1024;
const SAMPLE_LIMIT: usize = 4;
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Default, Serialize)]
pub struct Analysis {
    pub units: usize,
    pub text_identical: Option<bool>,
    pub moved_unchanged: usize,
    pub attributes: Vec<UnitAttribute>,
    pub references: Vec<References>,
    /// Signed change in table size only when replacing one compilation directory
    /// reproduces the entire second table, including all other strings.
    pub table_delta: Option<i64>,
    pub table_unit: Option<usize>,
    pub linked_references: usize,
    pub warnings: Vec<String>,
}

#[derive(Serialize)]
pub struct UnitAttribute {
    pub unit: usize,
    pub name: &'static str,
    pub changed: bool,
    pub left: Location,
    pub right: Location,
}

#[derive(Clone, Serialize)]
pub struct Location {
    /// File offsets of the encoded field and the string (excluding its terminator).
    pub field: Range<usize>,
    pub string: Range<usize>,
    pub section: &'static str,
    /// String offset relative to its section, including for inline strings.
    pub offset: usize,
    /// File range of the ELF RELA addend that supplies this offset, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relocation: Option<Range<usize>>,
}

#[derive(Serialize)]
pub struct References {
    pub section: &'static str,
    pub compared: usize,
    pub shifted: usize,
    pub shifted_bytes: usize,
    pub linked: usize,
    /// Differing bytes in linked offsets stored at identical file intervals.
    pub linked_file_bytes: usize,
    #[serde(skip)]
    pub(crate) encodings: Vec<Encoding>,
    pub changed_targets: usize,
    pub samples: Vec<Shift>,
}

// Retain coordinates for every proven link until the positional pass. The
// public samples are deliberately truncated and cannot supply exact counts.
#[derive(Clone, Serialize)]
pub struct Encoding {
    pub left: Range<usize>,
    pub right: Range<usize>,
    pub storage: &'static str,
}

#[derive(Serialize)]
pub struct Shift {
    pub linked: bool,
    pub name: &'static str,
    pub left: Location,
    pub right: Location,
}

impl References {
    fn new(section: &'static str) -> Self {
        Self {
            section,
            compared: 0,
            shifted: 0,
            shifted_bytes: 0,
            linked: 0,
            linked_file_bytes: 0,
            encodings: Vec::new(),
            changed_targets: 0,
            samples: Vec::new(),
        }
    }

    fn record(
        &mut self,
        name: &'static str,
        l: &Location,
        r: &Location,
        changed: bool,
        analysis: &Analysis,
    ) {
        self.compared += 1;
        if changed {
            self.changed_targets += 1;
        } else if l.offset != r.offset {
            self.shifted += 1;
            let changed_bytes = l
                .offset
                .to_le_bytes()
                .iter()
                .zip(r.offset.to_le_bytes())
                .filter(|(a, b)| **a != *b)
                .count();
            self.shifted_bytes += changed_bytes;
            let linked = matches!(l.section, STR | ".debug_str")
                && analysis.table_delta == Some(r.offset as i64 - l.offset as i64)
                && analysis.attributes.iter().any(|attr| {
                    attr.name == "DW_AT_comp_dir"
                        && Some(attr.unit) == analysis.table_unit
                        && l.string.start > attr.left.string.end
                        && r.string.start > attr.right.string.end
                });
            if linked {
                self.linked += 1;
                let left = l.relocation.as_ref().unwrap_or(&l.field);
                let right = r.relocation.as_ref().unwrap_or(&r.field);
                if left.len() == right.len() {
                    self.encodings.push(Encoding {
                        left: left.clone(),
                        right: right.clone(),
                        storage: if l.relocation.is_some() {
                            "rela_addend"
                        } else {
                            "field"
                        },
                    });
                }
                if left == right {
                    self.linked_file_bytes += changed_bytes;
                }
            }
            if self.samples.len() < SAMPLE_LIMIT {
                self.samples.push(Shift {
                    linked,
                    name,
                    left: l.clone(),
                    right: r.clone(),
                });
            }
        }
    }
}

struct Image<'a> {
    data: &'a Source<'a>,
    layout: &'a Layout,
}

impl<'a> Image<'a> {
    fn is_elf(&self) -> bool {
        self.layout.format == "ELF 64"
    }

    fn name<'s>(&self, name: &'s str) -> &'s str {
        if !self.is_elf() {
            return name;
        }
        match name {
            INFO => ".debug_info",
            STR => ".debug_str",
            LINE => ".debug_line_str",
            "__DWARF,__debug_abbrev" => ".debug_abbrev",
            _ => name,
        }
    }

    fn region(&self, name: &str) -> Option<&'a Region> {
        let name = self.name(name);
        self.layout.sections().find(|s| s.name == name)
    }

    fn bytes(&self, section: &Region) -> Result<&'a [u8]> {
        self.data
            .read_bytes_at(section.span.start as u64, section.span.len() as u64)
            .map_err(|_| INVALID)
    }

    fn string(&self, loc: &Location) -> Result<&'a [u8]> {
        let section = self.region(loc.section).ok_or(INVALID)?;
        self.bytes(section)?
            .get(loc.offset..loc.offset + loc.string.len())
            .ok_or(INVALID)
    }

    fn resolve(
        &self,
        field: Range<usize>,
        section: &'static str,
        offset: usize,
    ) -> Result<Location> {
        let region = self.region(section).ok_or(INVALID)?;
        let tail = self.bytes(region)?.get(offset..).ok_or(INVALID)?;
        let len = tail
            .iter()
            .take(MAX_STRING + 1)
            .position(|&b| b == 0)
            .ok_or(if tail.len() > MAX_STRING {
                LIMIT
            } else {
                INVALID
            })?;
        let start = region.span.start + offset;
        Ok(Location {
            field,
            string: start..start + len,
            section,
            offset,
            relocation: None,
        })
    }
}

// Raw object offsets only make sense without a pending relocation at that field.
fn relocation_ranges(image: &Image<'_>, section: &Region) -> Result<Vec<Range<usize>>> {
    let (offset, count) = section.relocations;
    if count == 0 {
        return Ok(vec![]);
    }
    if count > MAX_FIELDS {
        return Err(LIMIT);
    }
    let table = image
        .data
        .read_bytes_at(offset as u64, (count * 8) as u64)
        .map_err(|_| INVALID)?;
    let mut ranges = Vec::with_capacity(count);
    for record in table.as_chunks::<8>().0 {
        let start = u32::from_le_bytes(record[..4].try_into().unwrap()) as usize;
        let len = 1usize << ((record[7] >> 1) & 3);
        if start + len > section.span.len() {
            return Err(INVALID);
        }
        ranges.push(start..start + len);
    }
    ranges.sort_unstable_by_key(|r| r.start);
    Ok(ranges)
}

struct Field {
    unit: usize,
    root: bool,
    tag: gimli::DwTag,
    name: gimli::DwAt,
    location: Location,
}

struct Parsed {
    units: usize,
    fields: Vec<Field>,
}

fn parse(image: &Image<'_>) -> Result<Parsed> {
    let info = image.region(INFO).ok_or("Missing __debug_info")?;
    let abbrev = image
        .region("__DWARF,__debug_abbrev")
        .ok_or("Missing __debug_abbrev")?;
    if info.span.len() > 16 * 1024 * 1024 || abbrev.span.len() > 1024 * 1024 {
        return Err(LIMIT);
    }
    let relocations = relocation_ranges(image, info)?;
    let elf = elf::Relocations::read(image)?;
    let debug = DebugInfo::new(image.bytes(info)?, LittleEndian);
    let abbrevs = DebugAbbrev::new(image.bytes(abbrev)?, LittleEndian);
    let mut units = debug.units();
    let mut result = Parsed {
        units: 0,
        fields: Vec::new(),
    };
    let mut cache = BTreeMap::new();
    let mut budget = 1_000_000usize;
    while let Some(unit) = units.next().map_err(|_| INVALID)? {
        result.units += 1;
        if result.units > 1024 {
            return Err(LIMIT);
        }
        // DWARF 5 places the unit type and address size before this offset.
        let at = unit.debug_info_offset().ok_or(INVALID)?.0
            + usize::from(unit.format().initial_length_size())
            + if unit.version() >= 5 { 4 } else { 2 };
        let (key, _) = elf.resolve(
            at..at + usize::from(unit.format().word_size()),
            ".debug_abbrev",
            unit.debug_abbrev_offset().0,
        )?;
        if !cache.contains_key(&key) && cache.len() >= 64 {
            return Err(LIMIT);
        }
        let abbrev = match cache.entry(key) {
            std::collections::btree_map::Entry::Vacant(v) => v.insert(
                abbrevs
                    .abbreviations(gimli::DebugAbbrevOffset(key))
                    .map_err(|_| INVALID)?,
            ),
            std::collections::btree_map::Entry::Occupied(v) => v.into_mut(),
        };
        let mut raw = unit.entries_raw(abbrev, None).map_err(|_| INVALID)?;
        let mut first = true;
        while !raw.is_empty() {
            budget = budget.checked_sub(1).ok_or(LIMIT)?;
            let depth = raw.next_depth();
            let Some(entry) = raw.read_abbreviation().map_err(|_| INVALID)? else {
                if depth <= 0 {
                    return Err(INVALID);
                }
                continue;
            };
            let root = first;
            if (root && entry.tag() != gimli::DW_TAG_compile_unit) || (!root && depth == 0) {
                return Err(UNSUPPORTED);
            }
            first = false;
            for &spec in entry.attributes() {
                budget = budget.checked_sub(1).ok_or(LIMIT)?;
                let start = raw
                    .next_offset()
                    .to_debug_info_offset(&unit)
                    .ok_or(INVALID)?
                    .0;
                let attr = raw.read_attribute(spec).map_err(|_| INVALID)?;
                let end = raw
                    .next_offset()
                    .to_debug_info_offset(&unit)
                    .ok_or(INVALID)?
                    .0;
                let field = info.span.start + start..info.span.start + end;
                let (table, offset) = match attr.raw_value() {
                    AttributeValue::DebugStrRef(o) => (STR, o.0),
                    AttributeValue::DebugLineStrRef(o) => (LINE, o.0),
                    AttributeValue::String(_) => (INFO, start),
                    AttributeValue::DebugStrOffsetsIndex(_) | AttributeValue::DebugStrRefSup(_) => {
                        return Err(UNSUPPORTED);
                    }
                    _ => continue,
                };
                if spec.form() == gimli::DW_FORM_indirect {
                    return Err(UNSUPPORTED);
                }
                if result.fields.len() >= MAX_FIELDS {
                    return Err(LIMIT);
                }
                let prior = relocations.partition_point(|r| r.start < end);
                if relocations[..prior]
                    .iter()
                    .rev()
                    .take_while(|r| r.start + 8 > start)
                    .any(|r| r.end > start)
                {
                    return Err("Relocated DWARF string field");
                }
                let table = image.name(table);
                let (resolved, relocation) = elf.resolve(start..end, table, offset)?;
                let mut location = image.resolve(field, table, resolved)?;
                location.relocation = relocation;
                result.fields.push(Field {
                    unit: result.units,
                    root,
                    tag: entry.tag(),
                    name: spec.name(),
                    location,
                });
            }
        }
        if first || raw.next_depth() != 0 {
            return Err(INVALID);
        }
    }
    if result.units == 0 {
        return Err(INVALID);
    }
    Ok(result)
}

fn compare_info(a: &Image<'_>, b: &Image<'_>, result: &mut Analysis) -> Result<()> {
    let left = parse(a).inspect_err(|e| {
        result.warnings.push(format!("A: {e}"));
    })?;
    let right = parse(b).inspect_err(|e| {
        result.warnings.push(format!("B: {e}"));
    })?;
    if left.units != right.units {
        return Err("Compilation unit counts differ");
    }
    result.units = left.units;
    let mut group = References::new(a.name(INFO));
    // Pair unit attributes by ordinal and name, and other references only at
    // corresponding field positions. Do not zip lists across inserted fields.
    let base_a = a.region(INFO).unwrap().span.start;
    let base_b = b.region(INFO).unwrap().span.start;
    let mut by_field = BTreeMap::new();
    let mut roots = BTreeMap::new();
    for f in &right.fields {
        by_field.insert(f.location.field.start - base_b, f);
        if f.root {
            roots.insert((f.unit, f.name.0), f);
        }
    }
    for f in &left.fields {
        let l = &f.location;
        let name = f.name.static_string().unwrap_or("DW_AT_unknown");
        if f.root
            && matches!(
                f.name,
                gimli::DW_AT_comp_dir | gimli::DW_AT_name | gimli::DW_AT_producer
            )
            && let Some(g) = roots.get(&(f.unit, f.name.0))
        {
            let r = &g.location;
            let changed = a.string(l)? != b.string(r)?;
            if result.attributes.len() < 48 {
                result.attributes.push(UnitAttribute {
                    unit: f.unit,
                    name,
                    changed,
                    left: l.clone(),
                    right: r.clone(),
                });
            } else if result.warnings.is_empty() {
                result
                    .warnings
                    .push("Only the first 48 unit attributes are retained".into());
            }
        }
    }
    for attr in &result.attributes {
        if attr.name != "DW_AT_comp_dir"
            || !attr.changed
            || attr.left.section != a.name(STR)
            || attr.right.section != b.name(STR)
        {
            continue;
        }
        let x = a.bytes(a.region(STR).unwrap())?;
        let y = b.bytes(b.region(STR).unwrap())?;
        let (l, r) = (&attr.left, &attr.right);
        if x[..l.offset] == y[..r.offset]
            && x[l.offset + l.string.len()..] == y[r.offset + r.string.len()..]
        {
            result.table_unit = Some(attr.unit);
            result.table_delta = Some(y.len() as i64 - x.len() as i64);
            break;
        }
    }
    for f in &left.fields {
        let l = &f.location;
        let name = f.name.static_string().unwrap_or("DW_AT_unknown");
        if l.section == a.name(INFO) {
            continue;
        }
        let Some(g) = by_field.get(&(l.field.start - base_a)) else {
            continue;
        };
        let r = &g.location;
        if f.unit != g.unit
            || f.tag != g.tag
            || f.name != g.name
            || l.section != r.section
            || l.field.len() != r.field.len()
            || l.relocation.is_some() != r.relocation.is_some()
        {
            continue;
        }
        group.record(name, l, r, a.string(l)? != b.string(r)?, result);
    }
    if group.compared
        != left
            .fields
            .iter()
            .filter(|f| f.location.section != a.name(INFO))
            .count()
        || group.compared
            != right
                .fields
                .iter()
                .filter(|f| f.location.section != a.name(INFO))
                .count()
    {
        result
            .warnings
            .push("Some DWARF references could not be paired by field offset and type".into());
    }
    result.references.push(group);
    Ok(())
}

pub(crate) fn analyze(
    a: &Source<'_>,
    b: &Source<'_>,
    left: &Layout,
    right: &Layout,
    sections: &[SectionDiff],
) -> Option<Analysis> {
    let a = Image {
        data: a,
        layout: left,
    };
    let b = Image {
        data: b,
        layout: right,
    };
    if [&a, &b]
        .iter()
        .any(|image| image.is_elf() && image.region(".zdebug_info").is_some())
    {
        return Some(Analysis {
            warnings: vec!["Compressed ELF debug sections are unsupported".into()],
            ..Analysis::default()
        });
    }
    if a.region(INFO).is_none() && b.region(INFO).is_none() {
        return None;
    }
    let text_identical = if a.is_elf() && b.is_elf() {
        let mut code = sections
            .iter()
            .filter(|s| {
                [left, right]
                    .iter()
                    .any(|layout| layout.sections().any(|r| r.executable && r.name == s.name))
            })
            .peekable();
        if code.peek().is_none() {
            None
        } else {
            Some(code.all(|s| s.different_bytes == 0))
        }
    } else {
        sections
            .iter()
            .find(|s| s.name == "__TEXT,__text")
            .map(|s| s.different_bytes == 0)
    };
    let mut result = Analysis {
        text_identical,
        moved_unchanged: sections.iter().filter(|s| s.status == "moved").count(),
        ..Analysis::default()
    };
    if left.format != right.format
        || (!a.is_elf()
            && (a.data.read_bytes_at(0, 4) != Ok(&[0xcf, 0xfa, 0xed, 0xfe])
                || b.data.read_bytes_at(0, 4) != Ok(&[0xcf, 0xfa, 0xed, 0xfe])))
    {
        result
            .warnings
            .push("DWARF requires matching little-endian layouts".into());
        return Some(result);
    }
    if let Err(reason) = compare_info(&a, &b, &mut result)
        && result.warnings.is_empty()
    {
        result.warnings.push(reason.into());
    }
    if !a.is_elf() {
        apple::analyze(&a, &b, &mut result);
    }
    result.linked_references = result.references.iter().map(|s| s.linked).sum();
    Some(result)
}

impl Analysis {
    pub(crate) fn hypothesis(&self, format: &str) -> Option<Finding> {
        let (subject,label,alternative,verification)=[
            ("DW_AT_comp_dir","Compilation directory",
             "A different build root or a different path mapping can change this value.",
             "Keep the source and compiler fixed. Map both roots to the same prefix, rebuild and compare the original bytes."),
            ("DW_AT_producer","Compiler description",
             "Compiler versions and recorded compiler options can both affect this string.",
             "Pin the compiler build and flags, rebuild both inputs and compare again."),
            ("DW_AT_name","Compilation unit name",
             "The source filename, generated unit name or path mapping may have changed.",
             "Check the source hashes, then rebuild with the same relative source name and mapping."),
        ].into_iter().find(|(name,..)|self.attributes.iter().any(|a|a.changed && a.name==*name))?;
        let mut explanation = format!("{label} changed ({subject}).");
        if let Some(delta) = self.table_delta {
            explanation.push_str(
                " Replacing the directory alone reproduces the second debug string table.",
            );
            if delta != 0 {
                explanation.push_str(&format!(" Table size changed by {delta:+} B."));
            }
        }
        if self.linked_references > 0 {
            explanation.push_str(&format!(
                " {} references shifted with it and still resolve to identical strings.",
                self.linked_references
            ));
        }
        let code = if format == "ELF 64" {
            "executable section"
        } else {
            "__text"
        };
        match self.text_identical {
            Some(true) => explanation.push_str(&format!(" The {code} bytes match.")),
            Some(false) => {
                explanation.push_str(&format!(" The {code} differences remain unexplained."))
            }
            None => (),
        }
        Some(Finding {
            status: "hypothesis",
            explanation,
            subject: Some(subject),
            alternative: Some(alternative),
            verification: Some(verification),
        })
    }
}
