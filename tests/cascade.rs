use bytewhy::{Options, compare_bytes};
use serde_json::Value;

// One Mach-O segment. Gaps, order and contents are independent inputs.
fn object(parts: &[(&str, usize, &[u8])]) -> Vec<u8> {
    let size = 72 + 80 * parts.len();
    let mut data = vec![0; 32 + size];
    for (p, val) in [
        (0, 0xfeedfacf_u32),
        (4, 0x100000c),
        (12, 1),
        (16, 1),
        (20, size as u32),
        (32, 0x19),
        (36, size as u32),
        (72, 32 + size as u32),
        (96, parts.len() as u32),
    ] {
        data[p..p + 4].copy_from_slice(&val.to_le_bytes());
    }
    for (i, (name, pad, bytes)) in parts.iter().enumerate() {
        data.resize(data.len() + pad, 0);
        let base = 104 + i * 80;
        let at = data.len() as u32;
        data[base..base + name.len()].copy_from_slice(name.as_bytes());
        data[base + 16..base + 22].copy_from_slice(b"__DATA");
        data[base + 40..base + 48].copy_from_slice(&(bytes.len() as u64).to_le_bytes());
        data[base + 48..base + 52].copy_from_slice(&at.to_le_bytes());
        data.extend_from_slice(bytes);
    }
    let length = (data.len() - 32 - size) as u64;
    data[64..72].copy_from_slice(&length.to_le_bytes());
    data[80..88].copy_from_slice(&length.to_le_bytes());
    data
}

fn check(a: &[u8], b: &[u8]) -> Value {
    let raw = compare_bytes(a, b, Options::default());
    assert_ne!(raw.finding.status, "confirmed");
    let count = (0..a.len().max(b.len()))
        .filter(|&i| a.get(i) != b.get(i))
        .count();
    assert_eq!(raw.different_bytes, count);
    let pair = serde_json::to_value(raw).unwrap();
    let view = &pair["attribution"];
    let sum = |counts: &Value| {
        counts
            .as_object()
            .expect("expected positional attribution")
            .values()
            .map(|v| v.as_u64().unwrap())
            .sum::<u64>()
    };
    assert_eq!(sum(&view["totals"]), count as u64);
    let rows = view["sections"].as_array().unwrap();
    let outside = view["outside_overlap"].as_u64().unwrap();
    assert_eq!(
        outside + rows.iter().map(|s| sum(&s["counts"])).sum::<u64>(),
        count as u64
    );
    for (kind, total) in view["totals"].as_object().unwrap() {
        let base = if kind == "unresolved" { outside } else { 0 };
        assert_eq!(
            base + rows
                .iter()
                .map(|s| s["counts"][kind].as_u64().unwrap())
                .sum::<u64>(),
            total.as_u64().unwrap()
        );
    }
    for s in rows {
        let shift = s["shift"].as_i64().unwrap();
        let samples = s["samples"].as_array().unwrap();
        assert_eq!(
            samples.len(),
            s["counts"]
                .as_object()
                .unwrap()
                .values()
                .filter(|v| v.as_u64().unwrap() > 0)
                .count()
        );
        for sample in samples {
            let p = sample["offset"].as_u64().unwrap() as usize;
            assert_ne!(a[p], b[p]);
            if matches!(
                sample["kind"].as_str().unwrap(),
                "intact_move" | "shifted_match"
            ) {
                assert_eq!(a[p], b[(p as i64 + shift) as usize]);
                assert_eq!(b[p], a[(p as i64 - shift) as usize]);
            }
        }
    }
    pair
}

#[test]
fn changed_lengths_and_gaps_propagate_without_counting_boundaries_twice() {
    let a = object(&[
        ("head", 0, b"abcdefgh"),
        ("mid", 0, b"hello"),
        ("tail", 0, b"0123456789"),
    ]);
    let b = object(&[
        ("head", 0, b"ax"),
        ("mid", 0, b"hello"),
        ("tail", 2, b"0123456789"),
    ]);
    for (x, y, sign) in [(&a, &b, 1), (&b, &a, -1)] {
        let r = check(x, y);
        let v = &r["attribution"];
        let rows = &v["sections"];
        assert_eq!(rows[0]["size_change"], -6 * sign);
        assert_eq!(rows[1]["shift"], -6 * sign);
        assert!(rows[1]["overlap"].is_null());
        assert_eq!(rows[2]["shift"], -4 * sign);
        assert_eq!(rows[2]["gap_change"], 2 * sign);
        assert_eq!(rows[2]["counts"]["intact_move"], 6);
        assert_eq!(v["totals"]["content"], 1);
        assert_eq!(v["totals"]["intact_move"], 6);
        assert_eq!(v["totals"]["unresolved"], v["outside_overlap"]);
    }
}

#[test]
fn one_sided_match_cannot_hide_an_edit_or_a_truncated_peer() {
    let a = object(&[("x", 0, b"abcdefghij")]);
    let b = object(&[("x", 2, b"abcXefg")]);
    for (x, y) in [(&a, &b), (&b, &a)] {
        let r = check(x, y);
        let row = &r["attribution"]["sections"][0];
        // The changed fourth byte affects both projections. The last two
        // positions in the overlap have no corresponding byte in the shorter section.
        assert_eq!(row["counts"]["shifted_match"], 3);
        assert_eq!(row["counts"]["unresolved"], 4);
        assert_eq!(row["counts"]["intact_move"], 0);
        assert_eq!(row["counts"]["moved_reference"], 0);
    }
}

#[test]
fn classification_ignores_coincidental_equality_and_range_retention() {
    let data = [0, 0, 1, 1].repeat(200_000);
    let a = object(&[("data", 0, &data)]);
    let b = object(&[("data", 1, &data)]);
    let r = check(&a, &b);
    assert!(r["omitted_ranges"].as_u64().unwrap() > 300_000);
    assert_eq!(r["attribution"]["totals"]["intact_move"], 399_999);
    assert_eq!(
        r["attribution"]["sections"][0]["samples"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(r.to_string().len() < 100_000);
    let root = std::env::temp_dir().join(format!("bytewhy-layout-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("a"), a).unwrap();
    std::fs::write(root.join("b"), b).unwrap();
    let file =
        bytewhy::compare_files_streaming(&root.join("a"), &root.join("b"), Options::default())
            .unwrap();
    assert_eq!(serde_json::to_value(file).unwrap(), r);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn reordered_neighbors_break_the_chain_and_unknown_inputs_have_no_layout() {
    let a = object(&[("one", 0, b"aaaaaa"), ("two", 0, b"bbbbbb")]);
    let b = object(&[("two", 0, b"bbbbbb"), ("one", 0, b"aaaaaa")]);
    let r = check(&a, &b);
    for row in r["attribution"]["sections"].as_array().unwrap() {
        assert!(row["gap_change"].is_null());
        assert!(row["overlap"].is_null());
    }
    assert_eq!(
        r["attribution"]["totals"]["unresolved"],
        r["different_bytes"]
    );
    for other in [&a[..], &b[..12], b"unrecognised"] {
        let r = serde_json::to_value(compare_bytes(&a, other, Options::default())).unwrap();
        assert!(r.get("attribution").is_none());
    }
}

#[test]
fn outside_counts_include_omitted_runs_eof_and_section_edges() {
    let chunk = 256 * 1024;
    let payload = [0, 0, 1, 1].repeat(chunk / 2 + 6);
    let a = object(&[("x", 0, &payload), ("y", 0, b"abcd"), ("z", 0, b"abcd")]);
    let mut b = object(&[("x", 1, &payload), ("y", 0, b"b"), ("z", 0, b"xyef")]);
    b[344] = 5; // first byte of B's gap, directly before x
    for (x, y) in [(&a, &b), (&b, &a)] {
        let r = check(x, y);
        assert!(r["omitted_ranges"].as_u64().unwrap() > 100_000);
        let outside = &r["attribution"]["outside"];
        assert_eq!(outside["eof"], 2);
        assert_eq!(outside["section_edge"], 1);
        assert_eq!(outside["cross_section"], 3);
        assert_eq!(
            outside["non_section"],
            x[..344]
                .iter()
                .zip(&y[..344])
                .filter(|(l, r)| l != r)
                .count()
        );
        assert_eq!(
            outside
                .as_object()
                .unwrap()
                .values()
                .map(|v| v.as_u64().unwrap())
                .sum::<u64>(),
            r["attribution"]["outside_overlap"]
        );
    }
}

#[test]
fn renderers_distinguish_movement_from_a_causal_claim() {
    let a = object(&[("private-section", 0, b"hello world!")]);
    let b = object(&[("private-section", 2, b"hello world!")]);
    let report = bytewhy::Report::pair(compare_bytes(&a, &b, Options::default()));
    let terminal = report.terminal();
    assert!(terminal.contains("Layout at file offsets"));
    assert!(terminal.contains("10 intact move"));
    assert!(terminal.contains("shift +2 B"));
    assert!(!terminal.contains("confirmed"));
    let summary = report.markdown();
    assert!(summary.contains("10 intact move"));
    assert!(!summary.contains("private-section"));
    let html = report.html().unwrap();
    for label in [
        "Layout effects",
        "layoutSelection",
        "layoutInspect",
        "layoutLink",
    ] {
        assert!(html.contains(label), "{label}");
    }
}

#[test]
fn generated_short_sections_match_a_relative_index_oracle() {
    let mut seed = 403u32;
    let mut next = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 24) as usize
    };
    for _ in 0..500 {
        let (pad_a, pad_b) = (next() % 9, next() % 9);
        let mut make = || {
            (0..1 + next() % 24)
                .map(|_| (next() % 4) as u8)
                .collect::<Vec<_>>()
        };
        let (a, b) = (make(), make());
        let left = object(&[("one", pad_a, &a)]);
        let right = object(&[("one", pad_b, &b)]);
        if left == right {
            continue;
        }
        let result = check(&left, &right);
        let counts = &result["attribution"]["totals"];
        let (mut shifted, mut edited, mut unresolved) = (0, 0, 0);
        for p in pad_a.max(pad_b)..(pad_a + a.len()).min(pad_b + b.len()) {
            let (u, v) = (p - pad_a, p - pad_b);
            if a[u] == b[v] {
                continue;
            }
            if u == v {
                edited += 1;
            } else if a.get(v) == Some(&b[v]) && b.get(u) == Some(&a[u]) {
                shifted += 1;
            } else {
                unresolved += 1;
            }
        }
        assert_eq!(counts["content"], edited);
        assert_eq!(
            counts["intact_move"].as_u64().unwrap() + counts["shifted_match"].as_u64().unwrap(),
            shifted
        );
        assert_eq!(
            counts["unresolved"].as_u64().unwrap()
                - result["attribution"]["outside_overlap"].as_u64().unwrap(),
            unresolved
        );
    }
}
