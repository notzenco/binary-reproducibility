use bytewhy::{Options, compare_bytes};
use serde_json::{Value, json};

// Minimal little-endian Mach-O. Every test controls the DWARF payload and offsets.
fn object(sections: &[(&str, &[u8])]) -> Vec<u8> {
    let size = 72 + 80 * sections.len();
    let mut bytes = vec![0; 32 + size];
    for (pos, v) in [
        (0, 0xfeedfacf_u32),
        (4, 0x100000c),
        (12, 1),
        (16, 1),
        (20, size as u32),
        (32, 0x19),
        (36, size as u32),
        (72, 32 + size as u32),
        (96, sections.len() as u32),
    ] {
        bytes[pos..pos + 4].copy_from_slice(&v.to_le_bytes());
    }
    for (i, (name, data)) in sections.iter().enumerate() {
        let p = 104 + 80 * i;
        let off = bytes.len() as u32;
        bytes[p..p + name.len()].copy_from_slice(name.as_bytes());
        bytes[p + 16..p + 23].copy_from_slice(b"__DWARF");
        bytes[p + 40..p + 48].copy_from_slice(&(data.len() as u64).to_le_bytes());
        bytes[p + 48..p + 52].copy_from_slice(&off.to_le_bytes());
        bytes.extend_from_slice(data);
    }
    let len = (bytes.len() - 32 - size) as u64;
    bytes[64..72].copy_from_slice(&len.to_le_bytes());
    bytes[80..88].copy_from_slice(&len.to_le_bytes());
    bytes
}

// DWARF v4 root with comp_dir, name and producer (strp), then a non-string data4.
const ABBREV: &[u8] = &[
    1, 0x11, 0, 0x1b, 0x0e, 3, 0x0e, 0x25, 0x0e, 0x11, 6, 0, 0, 0,
];
fn unit(root: &[u8], name: &[u8], producer: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let mut info = vec![24, 0, 0, 0, 4, 0, 0, 0, 0, 0, 8, 1];
    let mut strings = Vec::new();
    for s in [root, name, producer] {
        info.extend_from_slice(&(strings.len() as u32).to_le_bytes());
        strings.extend_from_slice(s);
        strings.push(0);
    }
    info.extend_from_slice(&(root.len() as u32 + 1).to_le_bytes());
    (info, strings)
}
fn fixture(info: &[u8], strings: &[u8]) -> Vec<u8> {
    object(&[
        ("__debug_info", info),
        ("__debug_abbrev", ABBREV),
        ("__debug_str", strings),
    ])
}
fn compare(a: &[u8], b: &[u8]) -> Value {
    serde_json::to_value(compare_bytes(a, b, Options::default())).unwrap()
}

#[test]
fn follows_declared_fields_and_excludes_lookalike_integers() {
    let (a, x) = unit(b"/private/long", b"file.rs", b"example compiler");
    let (b, y) = unit(b"/src", b"file.rs", b"example compiler");
    let (left, right) = (fixture(&a, &x), fixture(&b, &y));
    let report = compare(&left, &right);
    let d = &report["dwarf"];
    assert_eq!(d["units"], 1);
    assert_eq!(d["warnings"], json!([]));
    assert_eq!(d["attributes"][0]["name"], "DW_AT_comp_dir");
    assert_eq!(d["attributes"][0]["changed"], true);
    assert_eq!(d["attributes"][1]["name"], "DW_AT_name");
    assert_eq!(d["attributes"][1]["changed"], false);
    assert_eq!(d["attributes"][2]["name"], "DW_AT_producer");
    assert_eq!(d["attributes"][2]["changed"], false);
    let info = &d["references"][0];
    assert_eq!(info["section"], "__DWARF,__debug_info");
    assert_eq!(info["shifted"], 2);
    assert_eq!(
        info["samples"][0]["left"]["field"],
        json!({"start":360,"end":364})
    );
    assert_eq!(info["samples"][0]["left"]["offset"], 14);
    assert_eq!(info["samples"][0]["right"]["offset"], 5);
    assert_eq!(d["table_delta"], -9);
    assert_ne!(report["finding"]["status"], "confirmed");
    for secret in ["/private/long", "/src", "file.rs", "example compiler"] {
        assert!(!report.to_string().contains(secret));
    }
}

#[test]
fn compares_resolved_strings_even_when_the_pointer_is_unchanged() {
    let (a, x) = unit(b"/src", b"a.rs", b"cc-1");
    let (b, y) = unit(b"/src", b"b.rs", b"cc-2");
    let result = compare(&fixture(&a, &x), &fixture(&b, &y));
    let d = &result["dwarf"];
    assert_eq!(d["attributes"][0]["changed"], false);
    assert_eq!(d["attributes"][1]["changed"], true);
    assert_eq!(d["attributes"][2]["changed"], true);
    assert_eq!(d["references"][0]["shifted"], 0);
    assert!(d["table_delta"].is_null());
}

#[test]
fn invalid_offsets_and_truncated_units_leave_raw_evidence() {
    let (info, x) = unit(b"/src", b"a.rs", b"cc-1");
    let good = fixture(&info, &x);
    let mut bad = info.clone();
    bad[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
    for b in [
        fixture(&bad, &x),
        fixture(&info[..14], &x),
        fixture(&info, &x[..x.len() - 1]),
    ] {
        let pair = compare(&good, &b);
        assert_eq!(pair["identical"], false);
        assert!(pair["different_bytes"].as_u64().unwrap() > 0);
        assert!(!pair["dwarf"]["warnings"].as_array().unwrap().is_empty());
        assert!(pair["dwarf"]["attributes"].as_array().unwrap().is_empty());
        assert_ne!(pair["finding"]["status"], "confirmed");
    }
}

#[test]
fn inline_strings_and_multiple_units_use_file_coordinates() {
    let abbr = [1, 0x11, 0, 0x1b, 8, 0, 0, 0];
    let unit = |last: u8| vec![11, 0, 0, 0, 4, 0, 0, 0, 0, 0, 8, 1, b'/', last, 0];
    let make = |last| {
        object(&[
            ("__debug_info", &[unit(b'a'), unit(last)].concat()),
            ("__debug_abbrev", &abbr),
        ])
    };
    let report = compare(&make(b'b'), &make(b'c'));
    let d = &report["dwarf"];
    assert_eq!(d["units"], 2);
    assert_eq!(d["attributes"][1]["changed"], true);
    assert_eq!(
        d["attributes"][1]["left"]["string"],
        json!({"start":291,"end":293})
    );
    assert_eq!(
        d["attributes"][1]["left"]["section"],
        "__DWARF,__debug_info"
    );
    assert!(d["table_delta"].is_null());
}

#[test]
fn relocated_string_fields_do_not_claim_a_directory() {
    let (info, x) = unit(b"/src", b"a.rs", b"cc-1");
    let a = fixture(&info, &x);
    let mut b = a.clone();
    let offset = b.len() as u32;
    b[160..164].copy_from_slice(&offset.to_le_bytes());
    b[164..168].copy_from_slice(&1u32.to_le_bytes());
    b.extend_from_slice(&[12, 0, 0, 0, 0, 0, 0, 4]);
    let report = compare(&a, &b);
    assert!(
        report["dwarf"]["warnings"][0]
            .as_str()
            .unwrap()
            .contains("Relocated")
    );
    assert_eq!(report["dwarf"]["attributes"], json!([]));
}

#[test]
fn v5_line_strings_are_distinct_from_the_main_string_table() {
    // A DWARF v5 compile unit with a DW_FORM_line_strp directory at offset 1.
    let make = |line_strings: &[u8]| {
        object(&[
            (
                "__debug_info",
                &[13, 0, 0, 0, 5, 0, 1, 8, 0, 0, 0, 0, 1, 1, 0, 0, 0],
            ),
            ("__debug_abbrev", &[1, 0x11, 0, 0x1b, 0x1f, 0, 0, 0]),
            ("__debug_line_str", line_strings),
            ("__debug_str", b"\0unrelated\0"),
        ])
    };
    let a = make(b"\0/first\0");
    let b = make(b"\0/other\0");
    let pair = compare(&a, &b);
    let d = &pair["dwarf"];
    assert_eq!(d["warnings"], json!([]));
    let directory = &d["attributes"][0];
    assert_eq!(directory["changed"], true);
    let left = &directory["left"];
    assert_eq!(left["section"], "__DWARF,__debug_line_str");
    assert_eq!(left["offset"], 1);
    let start = left["string"]["start"].as_u64().unwrap() as usize;
    assert_eq!(&a[start..start + 6], b"/first");
    assert_eq!(d["references"][0]["changed_targets"], 1);
    assert!(d["table_delta"].is_null());
    assert_eq!(d["linked_references"], 0);
}

#[test]
fn the_string_limit_is_inclusive_and_does_not_limit_the_raw_scan() {
    let make = |len| {
        let (info, strings) = unit(&vec![b'a'; len], b"unit.rs", b"cc");
        fixture(&info, &strings)
    };
    let at_limit = make(16 * 1024);
    let beyond_limit = make(16 * 1024 + 1);
    let valid = compare(&at_limit, &at_limit);
    assert_eq!(valid["dwarf"]["warnings"], json!([]));
    assert_eq!(valid["dwarf"]["attributes"][0]["name"], "DW_AT_comp_dir");
    let partial = compare(&at_limit, &beyond_limit);
    assert_eq!(
        partial["dwarf"]["warnings"],
        json!(["B: DWARF analysis limit reached"])
    );
    assert_eq!(partial["dwarf"]["attributes"], json!([]));
    let mismatches = at_limit
        .iter()
        .zip(&beyond_limit)
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(partial["different_bytes"], mismatches + 1);
    assert_eq!(partial["identical"], false);
}

#[test]
fn coincident_directory_and_producer_edits_are_not_a_single_table_edit() {
    let (i, a) = unit(b"/first", b"source.rs", b"original");
    let (j, b) = unit(b"/second", b"source.rs", b"modified");
    let report = compare(&fixture(&i, &a), &fixture(&j, &b));
    assert_eq!(report["dwarf"]["attributes"][0]["changed"], true);
    assert_eq!(report["dwarf"]["attributes"][2]["changed"], true);
    assert!(report["dwarf"]["table_delta"].is_null());
}

// HASH v1. The DIE offset stored after the count is intentionally identical
// to the string pointer so a blind integer scan would count it twice.
fn apple_case(root: &[u8], mutate: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let (i, x) = unit(root, b"file.rs", b"compiler");
    let off = root.len() as u32 + 1;
    let mut apple = Vec::new();
    let hash = b"file.rs".iter().fold(5381u32, |acc, &b| {
        acc.wrapping_mul(33).wrapping_add(b as u32)
    });
    for word in [
        0x48415348, 1, 1, 1, 12, 0, 1, 0x00060001, 0, hash, 44, off, 1, off, 0,
    ] {
        apple.extend_from_slice(&word.to_le_bytes());
    }
    mutate(&mut apple);
    object(&[
        ("__debug_info", &i),
        ("__debug_abbrev", ABBREV),
        ("__debug_str", &x),
        ("__apple_names", &apple),
    ])
}

#[test]
fn apple_chains_count_references_but_skip_atom_values() {
    let a = apple_case(b"/private/long", |_| {});
    let b = apple_case(b"/src", |_| {});
    let r = compare(&a, &b);
    let d = &r["dwarf"];
    assert_eq!(d["warnings"], json!([]));
    let apple = &d["references"][1];
    assert_eq!(apple["section"], "__DWARF,__apple_names");
    assert_eq!(apple["shifted"], 1);
    assert_eq!(apple["samples"][0]["left"]["field"]["start"], a.len() - 16);
    assert_eq!(apple["samples"][0]["right"]["field"]["start"], b.len() - 16);
    assert_eq!(apple["shifted_bytes"], 1);
    assert_eq!(apple["linked"], 1);
    assert_eq!(apple["samples"][0]["linked"], true);
    assert_eq!(d["references"][0]["linked"], 2);
    assert_eq!(d["linked_references"], 3);
    assert_eq!(d["references"][0]["shifted_bytes"], 2);
    assert_ne!(r["finding"]["status"], "confirmed");
}

#[test]
fn incomplete_apple_chains_are_never_promoted_to_evidence() {
    let a = apple_case(b"/first", |_| {});
    for index in [0, 4, 28, 40, 44, 48, 56] {
        let b = apple_case(b"/src", |bytes| {
            bytes[index..index + 4].copy_from_slice(&u32::MAX.to_le_bytes())
        });
        let r = compare(&a, &b);
        let d = &r["dwarf"];
        assert!(d["warnings"][0].as_str().unwrap().contains("__apple_names"));
        assert_eq!(d["references"].as_array().unwrap().len(), 1);
        assert_eq!(d["linked_references"], 2);
    }
}

#[test]
fn diverging_tables_do_not_gain_links_from_a_matching_offset_delta() {
    let a = apple_case(b"/first", |_| {});
    let mut b = apple_case(b"/src", |_| {});
    let i = b.windows(8).position(|x| x == b"compiler").unwrap();
    b[i] = b'C';
    let r = compare(&a, &b);
    assert_eq!(r["dwarf"]["references"][1]["shifted"], 1);
    assert_eq!(r["dwarf"]["references"][1]["samples"][0]["linked"], false);
    assert_eq!(r["dwarf"]["linked_references"], 0);
    assert!(r["dwarf"]["table_delta"].is_null());
}

#[test]
fn findings_name_the_specific_input_and_an_independent_check() {
    let initial = unit(b"/first", b"lib.rs", b"compiler");
    let a = fixture(&initial.0, &initial.1);
    for (other, subject) in [
        (unit(b"/other", b"lib.rs", b"compiler"), "DW_AT_comp_dir"),
        (unit(b"/first", b"src.rs", b"compiler"), "DW_AT_name"),
        (unit(b"/first", b"lib.rs", b"compiler2"), "DW_AT_producer"),
    ] {
        let b = fixture(&other.0, &other.1);
        let report = compare(&a, &b);
        let finding = &report["finding"];
        assert_eq!(finding["status"], "hypothesis");
        assert_eq!(finding["subject"], subject);
        assert!(finding["alternative"].is_string());
        assert!(finding["verification"].is_string());
        assert!(finding["explanation"].as_str().unwrap().contains(subject));
    }
}

#[test]
fn changed_code_is_not_attributed_to_debug_paths() {
    let make = |root: &[u8], code: u8| {
        let (info, strings) = unit(root, b"lib.rs", b"compiler");
        let mut data = object(&[
            ("__debug_info", &info),
            ("__debug_abbrev", ABBREV),
            ("__debug_str", &strings),
            ("__text", &[code]),
        ]);
        data[360..367].copy_from_slice(b"__TEXT\0");
        data
    };
    let report = compare(&make(b"/first", 4), &make(b"/src", 6));
    assert_eq!(report["dwarf"]["text_identical"], false);
    assert!(
        report["finding"]["explanation"]
            .as_str()
            .unwrap()
            .contains("__text")
    );
    assert!(
        report["finding"]["explanation"]
            .as_str()
            .unwrap()
            .contains("unexplained")
    );
}

#[test]
fn all_renderers_show_the_chain_without_disclosing_debug_text() {
    let a = apple_case(b"/do-not-display", |_| {});
    let b = apple_case(b"/src", |_| {});
    let r = bytewhy::Report::pair(compare_bytes(&a, &b, Options::default()));
    let text = r.terminal();
    let html = r.html().unwrap();
    assert!(text.contains("DW_AT_comp_dir"));
    assert!(text.contains("3 linked references"));
    assert!(text.contains("A [436..440)"));
    assert!(text.contains("Verify"));
    assert!(html.contains("Debug evidence"));
    assert!(html.contains("String references"));
    for rendered in [text, html, r.json().unwrap()] {
        assert!(!rendered.contains("/do-not-display"));
        assert!(!rendered.contains("file.rs"));
    }
}

#[test]
fn errors_are_visible_outside_json() {
    let (i, s) = unit(b"/src", b"main", b"cc");
    let r = bytewhy::Report::pair(compare_bytes(
        &fixture(&i, &s),
        &fixture(&i[..10], &s),
        Options::default(),
    ));
    assert!(r.terminal().contains("Invalid or incomplete DWARF"));
    assert!(r.html().unwrap().contains("dwarf?.warnings"));
}

#[test]
fn positional_evidence_distinguishes_reference_bytes_from_lookalikes() {
    let (a, x) = unit(b"/private/long", b"file.rs", b"example compiler");
    let (b, y) = unit(b"/src", b"file.rs", b"example compiler");
    let r = compare(&fixture(&a, &x), &fixture(&b, &y));
    let totals = &r["attribution"]["totals"];
    assert_eq!(totals["reference"], 2);
    assert_eq!(
        totals["content"], 1,
        "same numeric delta in a non-string field"
    );
    assert_eq!(
        totals["string_table"],
        x.iter().zip(&y).filter(|(u, v)| u != v).count()
    );
    assert_ne!(r["finding"]["status"], "confirmed");
    let mut diverged = y;
    let end = diverged.len();
    diverged[end - 2] ^= 1;
    let r = compare(&fixture(&a, &x), &fixture(&b, &diverged));
    assert_eq!(r["attribution"]["totals"]["reference"], 0);
    assert_eq!(r["attribution"]["totals"]["string_table"], 0);
}

#[test]
fn shifted_offsets_require_both_a_link_and_the_right_physical_position() {
    let build = |root: &[u8], changed: bool| {
        let (mut info, mut strings) = unit(root, b"file.rs", b"example compiler");
        // Put the table first so a shorter directory moves the pointers too.
        // Only the name and producer are string references.
        if changed {
            let end = strings.len();
            strings[end - 2] ^= 1;
        }
        info[24..28].fill(0);
        object(&[
            ("__debug_str", &strings),
            ("__debug_info", &info),
            ("__debug_abbrev", ABBREV),
        ])
    };
    let a = build(b"/abc", false);
    let b = build(b"/ab", false);
    for (l, r) in [(&a, &b), (&b, &a)] {
        let d = compare(l, r);
        let row = d["attribution"]["sections"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == "__DWARF,__debug_info")
            .unwrap();
        assert_eq!(row["counts"]["moved_reference"], 4);
        let sample = row["samples"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["kind"] == "moved_reference")
            .unwrap();
        let field = &sample["encodings"][0];
        let read = |key: &str, bytes: &[u8]| {
            let start = field[key]["start"].as_u64().unwrap() as usize;
            let end = field[key]["end"].as_u64().unwrap() as usize;
            u32::from_le_bytes(bytes[start..end].try_into().unwrap()) as i64
        };
        assert_eq!(field["storage"], "field");
        assert_eq!(
            read("right", r) - read("left", l),
            d["dwarf"]["table_delta"]
        );
        assert_eq!(row["counts"]["unresolved"], 0);
        assert_eq!(row["counts"]["intact_move"], 0);
        assert_eq!(d["attribution"]["totals"]["reference"], 0);
    }
    let r = compare(&a, &build(b"/ab", true));
    assert_eq!(r["attribution"]["totals"]["moved_reference"], 0);
    assert!(r["attribution"]["totals"]["unresolved"].as_u64().unwrap() > 0);
}
