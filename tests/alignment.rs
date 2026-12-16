use bytewhy::{Options, compare_bytes};
use serde_json::Value;

fn result(a: &[u8], b: &[u8]) -> Value {
    let pair = compare_bytes(a, b, Options::default());
    let expected = a.iter().zip(b).filter(|(x, y)| x != y).count() + a.len().abs_diff(b.len());
    assert_eq!(pair.different_bytes, expected);
    assert_eq!(pair.identical, a == b);
    assert_ne!(pair.finding.status, "confirmed");
    serde_json::to_value(pair).unwrap()
}

fn check_cover(a: &[u8], b: &[u8], alignment: &Value) {
    let mut cursor = [0, 0];
    let mut matched = 0;
    let mut shifted = 0;
    let mut edits = 0;
    let mut unresolved = 0;
    for s in alignment["segments"]
        .as_array()
        .expect("expected an alignment")
    {
        let [x, y] = ["left", "right"].map(|k| {
            let r = &s[k];
            r["start"].as_u64().unwrap() as usize..r["end"].as_u64().unwrap() as usize
        });
        assert_eq!([x.start, y.start], cursor);
        assert!(!x.is_empty() || !y.is_empty());
        assert!(x.start <= x.end && y.start <= y.end);
        cursor = [x.end, y.end];
        let (l, r) = (&a[x.clone()], &b[y.clone()]);
        match s["kind"].as_str().unwrap() {
            "equal" => {
                assert_eq!(l, r);
                matched += x.len();
                if x.start != y.start {
                    shifted += x.len();
                }
            }
            "insertion" => {
                assert!(l.is_empty());
                edits += 1;
            }
            "deletion" => {
                assert!(r.is_empty());
                edits += 1;
            }
            "replacement" => {
                assert!(!x.is_empty() && !y.is_empty());
                assert_ne!(l, r);
                edits += 1;
            }
            "unresolved" => unresolved += 1,
            other => panic!("unexpected kind {other}"),
        }
    }
    assert_eq!(cursor, [a.len(), b.len()]);
    assert_eq!(alignment["matched_bytes"], matched);
    assert_eq!(alignment["shifted_bytes"], shifted);
    assert_eq!(alignment["edit_count"], edits);
    assert_eq!(alignment["complete"], unresolved == 0);
    assert_eq!(alignment["warning"].is_null(), unresolved == 0);
}

#[test]
fn two_insertions_and_reverse_deletions_retain_raw_results() {
    let a = b"start__middle__finish";
    let b = b"startXYZ__middle__!!finish";
    for (left, right, kind) in [
        (a.as_slice(), b.as_slice(), "insertion"),
        (b, a, "deletion"),
    ] {
        let r = result(left, right);
        assert!(r["single_edit"].is_null());
        let alignment = &r["alignment"];
        check_cover(left, right, alignment);
        assert_eq!(alignment["edit_count"], 2);
        assert_eq!(alignment["segments"][1]["kind"], kind);
        assert_eq!(alignment["segments"][3]["kind"], kind);
        assert_eq!(alignment["matched_bytes"], a.len());
        assert_eq!(alignment["shifted_bytes"], a.len() - 5);
    }
}

#[test]
fn insertion_and_deletion_can_cancel_in_file_size() {
    let a = b"head____middle////old-tail";
    let b = b"headnew-____middle////tail";
    assert_eq!(a.len(), b.len());
    let r = result(a, b);
    check_cover(a, b, &r["alignment"]);
    assert_eq!(r["alignment"]["shifted_bytes"], 14);
    assert_eq!(r["alignment"]["edit_count"], 2);
}

#[test]
fn large_shifts_cross_read_boundaries_in_both_directions() {
    let a: Vec<u8> = (0..800_000u32)
        .map(|i| (i.wrapping_mul(3283098751) >> 24) as u8)
        .collect();
    let b = [
        &a[..262_140],
        &[1; 91],
        &a[262_140..528_000],
        &a[528_033..],
        &[2; 58],
    ]
    .concat();
    for (left, right) in [(&a, &b), (&b, &a)] {
        let r = result(left, right);
        check_cover(left, right, &r["alignment"]);
        assert_eq!(r["alignment"]["complete"], true);
        assert_eq!(r["alignment"]["edit_count"], 3);
        assert!(r["alignment"]["shifted_bytes"].as_u64().unwrap() > 500_000);
    }
}

#[test]
fn unmatched_windows_and_excess_edits_are_explicitly_partial() {
    for (a, b) in [
        (vec![0; 180_000], vec![1; 180_000]),
        (
            (0..110u8).flat_map(|i| [i; 40]).collect(),
            (0..110u8)
                .flat_map(|i| [vec![i; 40], vec![220]].concat())
                .collect(),
        ),
    ] {
        let r = result(&a, &b);
        let alignment = &r["alignment"];
        check_cover(&a, &b, alignment);
        assert_eq!(alignment["complete"], false);
        assert!(alignment["edit_count"].as_u64().unwrap() <= 64);
        assert!(alignment["segments"].as_array().unwrap().len() <= 131);
    }
}

#[test]
fn repeated_data_is_deterministic_and_every_match_is_real() {
    let mut seen = 0;
    for k in 0..150usize {
        let a: Vec<_> = (0..k + 5).map(|i| ((i * 37 + k) % 7) as u8).collect();
        let b = [&a[..k / 3], &[1, 3, 2], &a[k / 3..k + 2], &[5], &a[k + 2..]].concat();
        let r = result(&a, &b);
        assert_eq!(r, result(&a, &b));
        if let Some(alignment) = r.get("alignment") {
            seen += 1;
            check_cover(&a, &b, alignment);
        }
    }
    assert!(seen > 100);
}

#[test]
fn renderers_distinguish_matched_spans_from_uncertain_ones() {
    for (x, y, note) in [
        (
            b"start__middle__finish".to_vec(),
            b"startXYZ__middle__!!finish".to_vec(),
            "16 matched at shifted offsets",
        ),
        (
            vec![0; 100_000],
            vec![1; 100_000],
            "No matching 16-byte anchor",
        ),
    ] {
        let report = bytewhy::Report::pair(compare_bytes(&x, &y, Options::default()));
        let text = report.terminal();
        assert!(text.contains("Alignment"));
        assert!(text.contains(note), "{text}");
        let html = report.html().unwrap();
        assert!(html.contains("Aligned ranges"));
        assert!(html.contains("alignmentRange"));
        assert!(!html.contains("startXYZ"));
    }
}

#[test]
fn a_single_coincidental_match_does_not_imply_a_shift() {
    let r = result(b"prefix-alpha-tail", b"prefix-bravo-tail");
    assert!(r.get("alignment").is_none());
}
