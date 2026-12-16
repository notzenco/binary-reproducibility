// Keep the source location as ordinary data even without debug information.
static ORIGIN: [u8; file!().len()] = *file!().as_bytes().first_chunk().unwrap();

fn main() {
    let line = std::env::args().nth(1).unwrap_or_default();
    let columns: usize = line.bytes().map(|b| if b == b'\t' { 4 } else { 1 }).sum();
    println!(
        "{} measured {columns} columns",
        String::from_utf8_lossy(&ORIGIN)
    );
}
