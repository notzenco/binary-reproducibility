//! Apple's HASH v1 lookup tables. Only chain keys address __debug_str.
//! The values following each key are fixed-width atoms, not string offsets.
use super::{Analysis, Image, LIMIT, Location, MAX_FIELDS, References, Result, STR};

const BAD: &str = "Invalid or unsupported Apple lookup table";
const TABLES: [&str; 4] = [
    "__DWARF,__apple_names",
    "__DWARF,__apple_namespac",
    "__DWARF,__apple_types",
    "__DWARF,__apple_objc",
];

fn word(bytes: &[u8], at: usize) -> Result<usize> {
    let data = bytes.get(at..at + 4).ok_or(BAD)?;
    Ok(u32::from_le_bytes(data.try_into().unwrap()) as usize)
}

fn keys(image: &Image<'_>, name: &str) -> Result<Vec<Location>> {
    let region = image.region(name).ok_or("Table missing from one input")?;
    let bytes = image.bytes(region);
    if region.relocations.1 != 0 || word(bytes, 0)? != 0x48415348 || word(bytes, 4)? != 1 {
        return Err(BAD);
    }
    let buckets = word(bytes, 8)?;
    let hashes = word(bytes, 12)?;
    let header_size = word(bytes, 16)?;
    let atoms = word(bytes, 24)?;
    if hashes > MAX_FIELDS || buckets > MAX_FIELDS || atoms > 32 {
        return Err(LIMIT);
    }
    if buckets == 0 || atoms == 0 || header_size != 8 + 4 * atoms {
        return Err(BAD);
    }
    let mut width = 0;
    for i in 0..atoms {
        width += match word(bytes, 28 + 4 * i)? >> 16 {
            0x0b => 1, // DW_FORM_data1
            0x05 => 2,
            0x06 => 4,
            0x07 => 8,
            _ => return Err(BAD),
        };
    }
    let directory = 20 + header_size;
    let offsets = directory + 4 * (buckets + hashes);
    let mut cursor = offsets + 4 * hashes;
    if cursor > bytes.len() {
        return Err(BAD);
    }
    for index in 0..buckets {
        let first = word(bytes, directory + index * 4)?;
        if first != u32::MAX as usize && first >= hashes {
            return Err(BAD);
        }
    }
    let mut result = Vec::new();
    for i in 0..hashes {
        // Restrict support to ordered contiguous chains. A corrupt directory
        // must not make the same field count twice or point inside atom data.
        if word(bytes, offsets + i * 4)? != cursor {
            return Err(BAD);
        }
        let first = cursor;
        loop {
            let key = word(bytes, cursor)?;
            if key == 0 {
                if cursor == first {
                    return Err(BAD);
                }
                cursor += 4;
                break;
            }
            let count = word(bytes, cursor + 4)?;
            if count == 0 || count > (bytes.len() - cursor - 8) / width {
                return Err(BAD);
            }
            if result.len() >= MAX_FIELDS {
                return Err(LIMIT);
            }
            let field = region.span.start + cursor;
            result.push(image.resolve(field..field + 4, STR, key)?);
            cursor += 8 + width * count;
        }
    }
    if cursor != bytes.len() {
        return Err(BAD);
    }
    Ok(result)
}

fn compare(
    a: &Image<'_>,
    b: &Image<'_>,
    name: &'static str,
    analysis: &Analysis,
) -> Result<References> {
    let left = keys(a, name)?;
    let right = keys(b, name)?;
    let mut group = References::new(name);
    let lbase = a.region(name).ok_or(BAD)?.span.start;
    let rbase = b.region(name).ok_or(BAD)?.span.start;
    if left.len() != right.len() {
        return Err("Different lookup table layouts");
    }
    for (l, r) in left.iter().zip(&right) {
        if l.field.start - lbase != r.field.start - rbase {
            return Err("Different lookup table layouts");
        }
        group.record(
            "Apple string offset",
            l,
            r,
            a.data[l.string.clone()] != b.data[r.string.clone()],
            analysis,
        );
    }
    Ok(group)
}

pub(super) fn analyze(a: &Image<'_>, b: &Image<'_>, analysis: &mut Analysis) {
    for name in TABLES {
        if a.region(name).is_none() && b.region(name).is_none() {
            continue;
        }
        match compare(a, b, name, analysis) {
            Ok(group) if group.compared > 0 => analysis.references.push(group),
            Ok(_) => (),
            Err(reason) => analysis.warnings.push(format!("{name}: {reason}")),
        }
    }
}
