use bytewhy::{Options, compare_bytes, verify_bytes};

fn word(data: &mut [u8], at: usize, value: u32) {
    data[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

// Small ELF64 with a string table, an executable section, a fileless .bss,
// padding and a trailer. Keep the section table fixed while moving code.
fn elf(offset: usize, code: &[u8; 4]) -> Vec<u8> {
    let mut b = vec![0; 456];
    b[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    let names = b"\0.shstrtab\0.text.meter\0.bss\0";
    b[offset..offset + 4].copy_from_slice(code);
    for (at, value) in [
        (16, 1 | 62 << 16),
        (20, 1),
        (40, 192),
        (52, 64),
        (58, 64 | 4 << 16),
        (62, 1),
        (256, 1),
        (260, 3),
        (280, 64),
        (288, names.len() as u32),
        (320, 11),
        (324, 1),
        (328, 6),
        (344, offset as u32),
        (352, 4),
        (384, 23),
        (388, 8),
        (392, 3),
        (408, 9000),
        (416, 5000),
    ] {
        word(&mut b, at, value);
    }
    b[64..64 + names.len()].copy_from_slice(names);
    b
}

#[test]
fn tracks_elf_sections_headers_gaps_and_non_file_backed_data() {
    let a = elf(104, b"abcd");
    let mut b = elf(112, b"abcd");
    b[48] = 1;
    b[99] = 1;
    b[450] = 1;
    let pair = compare_bytes(&a, &b, Options::default());
    assert_eq!(pair.left.format, "ELF 64");
    assert_eq!(pair.sections.len(), 2);
    let code = pair
        .sections
        .iter()
        .find(|s| s.name == ".text.meter")
        .unwrap();
    assert_eq!(code.status, "moved");
    assert_eq!(code.different_bytes, 0);
    let names: Vec<_> = pair
        .ranges
        .iter()
        .map(|r| r.extent().region.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "ELF header",
            "gap / padding",
            ".text.meter",
            "gap / padding",
            "section headers",
            "trailing / link data"
        ]
    );
    let c = elf(112, b"abc!");
    let report = verify_bytes([&a, &b], [&b, &c], Options::default());
    let v = report.verification.unwrap();
    assert_eq!(v.left_code.status, "unchanged");
    assert_eq!(v.right_code.status, "changed");
    assert_eq!(v.right_code.changes[0].first_change, Some(3));
}

#[test]
fn malformed_and_unsupported_elf_keep_raw_counts() {
    let a = elf(104, b"abcd");
    assert_eq!(
        compare_bytes(&a, &a, Options::default()).left.format,
        "ELF 64"
    );
    for (at, value) in [
        (40, u32::MAX),
        (344, 64),
        (344, 192),
        (344, u32::MAX),
        (320, 1000),
        (320, 1),
        (52, 0),
        (40, 0),
    ] {
        let mut b = a.clone();
        word(&mut b, at, value);
        let pair = compare_bytes(&a, &b, Options::default());
        assert!(pair.right.warning.unwrap().contains("ELF"));
        assert_eq!(pair.right.format, "raw");
        assert!(pair.sections.is_empty());
        assert_eq!(
            pair.different_bytes,
            a.iter().zip(&b).filter(|(x, y)| x != y).count()
        );
    }
    for i in [4, 5] {
        let mut b = a.clone();
        b[i] = if i == 4 { 1 } else { 2 };
        assert!(
            compare_bytes(&a, &b, Options::default())
                .right
                .warning
                .unwrap()
                .contains("ELF")
        );
    }
    for len in [4, 18, 64, 110, 383, 447] {
        let pair = compare_bytes(&a, &a[..len], Options::default());
        assert_eq!(pair.different_bytes, a.len() - len);
        assert_eq!(pair.right.format, "raw");
    }
}

#[test]
fn streaming_bounds_header_requests_without_losing_the_verdict() {
    use std::{fs, io::Write};
    let path = std::env::temp_dir().join(format!("bytewhy-elf-limit-{}", std::process::id()));
    let mut data = elf(104, b"abcd");
    // The declared name table is within the file, but beyond the metadata budget.
    word(&mut data, 288, 32 * 1024 * 1024 + 1);
    let mut f = fs::File::create_new(&path).unwrap();
    f.write_all(&data).unwrap();
    f.set_len(32 * 1024 * 1024 + 128).unwrap();
    drop(f);
    let pair = bytewhy::compare_files_streaming(&path, &path, Options::default()).unwrap();
    fs::remove_file(path).unwrap();
    assert!(pair.identical);
    assert_eq!(pair.left.format, "raw");
    assert!(pair.left.warning.unwrap().contains("32 MiB"));
    assert_eq!(pair.left.sha256, pair.right.sha256);
}

#[test]
fn investigation_categories_follow_executable_flags_before_section_names() {
    let a = elf(104, b"abcd");
    let mut b = a.clone();
    word(&mut b, 328, 2);
    let classify = |left: &[u8], right: &[u8], name: &str| {
        let pair = compare_bytes(left, right, Options::default());
        let sections = serde_json::to_value(pair.sections).unwrap();
        sections
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == name)
            .unwrap()["kind"]
            .clone()
    };
    assert_eq!(classify(&a, &a, ".text.meter"), "code");
    assert_eq!(classify(&b, &a, ".text.meter"), "code");
    assert_eq!(classify(&b, &b, ".text.meter"), "other");
    assert_eq!(classify(&a, &a, ".shstrtab"), "metadata");
    b[75..86].copy_from_slice(b".debug_info");
    assert_eq!(classify(&b, &b, ".debug_info"), "debug");
    word(&mut b, 328, 6);
    assert_eq!(classify(&b, &b, ".debug_info"), "code");
}
