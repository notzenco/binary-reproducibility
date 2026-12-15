use bytewhy::{Options, compare_bytes};

// Exhaust all short binary strings, including repeated prefixes and suffixes.
#[test]
fn positional_ranges_cover_exactly_the_mismatches() {
    let inputs: Vec<Vec<u8>> = (1..64u32)
        .map(|value| {
            (0..value.ilog2())
                .map(|bit| ((value >> bit) & 1) as u8)
                .collect()
        })
        .collect();
    for a in &inputs {
        for b in &inputs {
            let diff = compare_bytes(a, b, Options::default());
            let expected: Vec<_> = (0..a.len().max(b.len()))
                .filter(|&i| a.get(i) != b.get(i))
                .collect();
            let actual: Vec<_> = diff
                .ranges
                .iter()
                .flat_map(|r| r.extent().start..r.extent().end)
                .collect();
            assert_eq!(actual, expected);
            assert_eq!(diff.different_bytes, expected.len());
            assert_eq!(diff.identical, a == b);
            if let Some(edit) = diff.single_edit {
                let (mut longer, shorter) = if edit.kind == "insertion" {
                    (b.clone(), a)
                } else {
                    (a.clone(), b)
                };
                longer.drain(edit.offset..edit.offset + edit.length);
                assert_eq!(&longer, shorter);
            }
        }
    }
}
