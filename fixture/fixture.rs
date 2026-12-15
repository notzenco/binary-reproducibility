// A tiny integer meter for a line of text.
pub fn line_cost(line: &[u8]) -> u32 {
    let mut columns = 0u32;
    for &byte in line {
        let width = if byte == b'\t' { 4 } else { 1 };
        columns = columns.saturating_add(width);
    }
    columns
}
