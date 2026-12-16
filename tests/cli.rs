use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};

struct Pair(PathBuf);

impl Pair {
    fn new(tag: &str, a: &[u8], b: &[u8]) -> Self {
        let dir = std::env::temp_dir().join(format!("bytewhy-{}-{tag}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("private-alpha"), a).unwrap();
        fs::write(dir.join("private-bravo"), b).unwrap();
        Self(dir)
    }

    fn run(&self, args: &[&str], status: i32) -> Output {
        let out = Command::new(env!("CARGO_BIN_EXE_bytewhy"))
            .args(args)
            .arg(self.0.join("private-alpha"))
            .arg(self.0.join("private-bravo"))
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(status),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        out
    }

    fn compare(&self, exit: i32) -> Value {
        let bytes = self.run(&["--json"], exit).stdout;
        let report: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(report["schema_version"], 1);
        assert!(!report.to_string().contains("private-alpha"));
        report["comparisons"][0].clone()
    }
}
impl Drop for Pair {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn identical_and_one_edit_with_known_sha256() {
    let pair = Pair::new("same", b"abc", b"abc");
    let same = pair.compare(0);
    assert_eq!(same["identical"], true);
    assert_eq!(same["ranges"], json!([]));
    assert_eq!(
        same["left"]["sha256"],
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    fs::write(pair.0.join("private-bravo"), b"adc").unwrap();
    let result = pair.compare(1);
    assert_eq!(result["different_bytes"], 1);
    assert_eq!(
        result["ranges"][0]["left"],
        json!({"start":1,"end":2,"region":"raw"})
    );
    assert_eq!(result["finding"]["status"], "unexplained");
    assert_eq!(result["left"]["format"], "raw");
    let full = pair.run(&["--json", "--bytes", "--paths"], 1).stdout;
    let details: Value = serde_json::from_slice(&full).unwrap();
    assert_eq!(
        details["comparisons"][0]["ranges"][0]["left"]["preview"],
        "62"
    );
    assert!(details.to_string().contains("private-alpha"));
    assert_eq!(pair.run(&[], 1).stdout, pair.run(&[], 1).stdout);
    assert_eq!(fs::read(pair.0.join("private-alpha")).unwrap(), b"abc");
    assert_eq!(fs::read(pair.0.join("private-bravo")).unwrap(), b"adc");
}

#[test]
fn insertion_deletion_and_empty_inputs_retain_positional_truth() {
    for (tag, a, b, kind) in [
        (
            "insert",
            b"abxy".as_slice(),
            b"ab12xy".as_slice(),
            "insertion",
        ),
        ("delete", b"ab12xy", b"abxy", "deletion"),
    ] {
        let report = Pair::new(tag, a, b).compare(1);
        assert_eq!(
            report["single_edit"],
            json!({"kind":kind,"offset":2,"length":2})
        );
        assert_eq!(report["different_bytes"], 4);
        assert_eq!(report["ranges"].as_array().unwrap().len(), 2);
        let missing = if kind == "insertion" { "left" } else { "right" };
        assert!(report["ranges"][1][missing].is_null());
    }
    assert_eq!(
        Pair::new("empty", b"", b"").compare(0)["different_bytes"],
        0
    );
    assert_eq!(
        Pair::new("grow", b"", b"x").compare(1)["different_bytes"],
        1
    );
    assert!(Pair::new("complex", b"123", b"2B34").compare(1)["single_edit"].is_null());
}

#[test]
fn input_and_usage_errors_exit_two() {
    let pair = Pair::new("error", b"1", b"2");
    pair.run(&["--nope"], 2);
    pair.run(&["--json", "--html"], 2);
    fs::remove_file(pair.0.join("private-alpha")).unwrap();
    let out = pair.run(&[], 2);
    assert!(out.stdout.is_empty());
    assert!(!out.stderr.is_empty());
    fs::create_dir(pair.0.join("private-alpha")).unwrap();
    pair.run(&[], 2);
}

#[test]
fn fragmented_large_input_keeps_largest_and_bounds_the_report() {
    let a = vec![0; 8 * 1024 * 1024];
    let mut b = a.clone();
    for v in b.iter_mut().step_by(2) {
        *v = 1;
    }
    b.extend([2; 100]);
    let pair = Pair::new("many", &a, &b);
    let result = pair.compare(1);
    assert_eq!(result["different_bytes"], a.len() / 2 + 100);
    assert_eq!(result["range_count"], a.len() / 2 + 1);
    assert_eq!(result["ranges"].as_array().unwrap().len(), 256);
    assert_eq!(result["ranges"][255]["right"]["start"], a.len());
    assert_eq!(result["omitted_ranges"], a.len() / 2 + 1 - 256);
    assert!(pair.run(&["--html", "--bytes"], 1).stdout.len() < 180_000);
}

// A thin 64-bit object with one file-backed section, a gap and a tail.
fn macho(name: &[u8], offset: usize) -> Vec<u8> {
    let mut b = vec![0; offset + 6];
    let mut put = |p: usize, v: u32| b[p..p + 4].copy_from_slice(&v.to_le_bytes());
    for (pos, val) in [
        (0, 0xfeedfacf),
        (4, 0x100000c),
        (12, 1),
        (16, 1),
        (20, 152),
        (32, 0x19),
        (36, 152),
        (64, 4),
        (72, offset as u32),
        (80, 4),
        (96, 1),
        (144, 4),
        (152, offset as u32),
    ] {
        put(pos, val);
    }
    b[104..104 + name.len()].copy_from_slice(name);
    b[120..126].copy_from_slice(b"__TEXT");
    b[offset..offset + 4].copy_from_slice(b"abcd");
    b
}

#[test]
fn shifted_data_is_distinct_from_content_changes() {
    let a = macho(b"__text", 192);
    let mut b = macho(b"__text", 200);
    let moved = Pair::new("moved", &a, &b).compare(1);
    assert_eq!(moved["sections"][0]["status"], "moved");
    assert_eq!(moved["sections"][0]["different_bytes"], 0);
    assert_eq!(moved["sections"][0]["left"]["start"], 192);
    assert_eq!(moved["sections"][0]["right"]["start"], 200);
    b[201] = b'e';
    let changed = Pair::new("both", &a, &b).compare(1);
    assert_eq!(changed["sections"][0]["status"], "moved_and_changed");
    assert_eq!(changed["sections"][0]["different_bytes"], 1);
    assert_eq!(changed["sections"][0]["first_change"], 1);
}

#[test]
fn header_gap_section_and_tail_are_all_counted() {
    let a = macho(b"__text", 192);
    let mut b = a.clone();
    for off in [24, 191, 192, 195, 196] {
        b[off] ^= 1;
    }
    let result = Pair::new("gap", &a, &b).compare(1);
    assert_eq!(result["different_bytes"], 5);
    let labels: Vec<_> = result["ranges"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["left"]["region"].as_str().unwrap())
        .collect();
    assert_eq!(
        labels,
        [
            "header / commands",
            "gap / padding",
            "__TEXT,__text",
            "__TEXT,__text",
            "trailing / link data"
        ]
    );
}

#[test]
fn raw_fallback_for_truncated_or_unsupported_data() {
    let bytes = macho(b"__text", 192);
    for len in [4, 31, 90, 194] {
        let r = Pair::new(&format!("short{len}"), &bytes[..len], b"123").compare(1);
        assert_eq!(r["left"]["format"], "raw");
        assert!(r["left"]["warning"].as_str().unwrap().contains("Mach-O"));
        assert_eq!(r["right"]["format"], "raw");
        assert!(r["right"]["warning"].is_string());
    }
}

#[test]
fn html_is_offline_private_and_escapes_file_derived_text() {
    let a = macho(b"</script><img>", 192);
    let mut b = a.clone();
    b[193] = 0;
    let pair = Pair::new("escape", &a, &b);
    let html = String::from_utf8(pair.run(&["--html"], 1).stdout).unwrap();
    assert!(!html.contains("</script><img>"));
    assert!(
        html.contains(r"\u003c/script\u003e\u003cimg\u003e")
            || html.contains("&lt;/script&gt;&lt;img&gt;")
    );
    assert!(!html.contains("private-alpha"));
    assert!(!html.contains("61626364"));
    assert!(!html.contains("https://"));
    assert!(!html.contains("innerHTML"));
    assert_eq!(html.as_bytes(), pair.run(&["--html"], 1).stdout);
}

#[test]
fn singular_counts_and_format_limits_are_explicit() {
    let pair = Pair::new("singular", b"x", b"y");
    let out = String::from_utf8(pair.run(&[], 1).stdout).unwrap();
    assert!(out.contains("1 differing byte in 1 range\n"), "{out}");
    let report = pair.compare(1);
    assert_eq!(report["range_limit"], 256);
    assert_eq!(report["hex_byte_limit"], 16);
    fs::File::create(pair.0.join("private-bravo"))
        .unwrap()
        .set_len(256 * 1024 * 1024 + 1)
        .unwrap();
    let err = pair.run(&[], 2);
    assert!(String::from_utf8_lossy(&err.stderr).contains("256 MiB"));
}

#[test]
fn byte_preview_is_capped_and_html_embeds_the_json_result() {
    let pair = Pair::new("preview", &[0x2a; 64], &[0x2b; 64]);
    let json: Value = serde_json::from_slice(&pair.run(&["--json", "--bytes"], 1).stdout).unwrap();
    let html = String::from_utf8(pair.run(&["--html", "--bytes"], 1).stdout).unwrap();
    let data = html
        .split_once("id=\"report\">")
        .unwrap()
        .1
        .split_once("</script>")
        .unwrap()
        .0;
    assert_eq!(serde_json::from_str::<Value>(data).unwrap(), json);
    let preview = json["comparisons"][0]["ranges"][0]["right"]["preview"]
        .as_str()
        .unwrap();
    assert_eq!(preview.split(' ').collect::<Vec<_>>(), ["2b"; 16]);
}

#[test]
fn help_version_and_report_agree_with_the_manifest() {
    let version = env!("CARGO_PKG_VERSION");
    for flag in ["--help", "--version"] {
        let output = Command::new(env!("CARGO_BIN_EXE_bytewhy"))
            .arg(flag)
            .output()
            .unwrap();
        assert!(output.status.success());
        assert!(
            String::from_utf8(output.stdout)
                .unwrap()
                .contains(&format!("bytewhy {version}"))
        );
    }
    let pair = Pair::new("version", b"a", b"b");
    let json: Value = serde_json::from_slice(&pair.run(&["--json"], 1).stdout).unwrap();
    assert_eq!(json["tool_version"], version);
    assert_eq!(json["schema_version"], 1);
}

#[test]
fn verify_checks_each_builds_code_even_when_both_outputs_match() {
    let a = macho(b"__text", 192);
    let mut b = a.clone();
    b[193] = 0;
    let fixed = macho(b"__text", 200);
    let pair = Pair::new("code", &a, &b);
    fs::write(pair.0.join("fixed"), fixed).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_bytewhy"))
        .current_dir(&pair.0)
        .args([
            "verify",
            "--before",
            "private-alpha",
            "private-bravo",
            "--after",
            "fixed",
            "fixed",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    let v = &json["verification"];
    assert_eq!(v["left_code"]["status"], "unchanged");
    assert_eq!(v["right_code"]["status"], "changed");
    assert_eq!(v["right_code"]["changes"][0]["name"], "__TEXT,__text");
    assert_eq!(v["right_code"]["changes"][0]["first_change"], 1);
    let report = bytewhy::verify_bytes([&a, &b], [&a, &a], bytewhy::Options::default());
    assert!(report.terminal().contains("1 section checked"));
}

#[test]
fn stream_matches_slices_across_blocks_eof_and_preview_boundaries() {
    let block = 256 * 1024;
    let a = vec![0xab; block * 3 + 8];
    let mut b = a.clone();
    b[block - 2..2 * block + 11].fill(0x40);
    b[3 * block..].fill(0xcc);
    b.extend([0xdd; 20]);
    let pair = Pair::new("blocks", &a, &b);
    let streamed = pair.run(&["--stream", "--bytes", "--json"], 1);
    let expected = bytewhy::Report::pair(bytewhy::compare_bytes(
        &a,
        &b,
        bytewhy::Options {
            paths: false,
            bytes: true,
        },
    ));
    let parsed: Value = serde_json::from_slice(&streamed.stdout).unwrap();
    assert_eq!(parsed, serde_json::to_value(expected).unwrap());
    let c = &parsed["comparisons"][0];
    assert_eq!(c["range_count"], 3);
    assert_eq!(c["different_bytes"], block + 13 + 8 + 20);
    assert_eq!(c["ranges"][0]["left"]["end"], 2 * block + 11);
    assert_eq!(c["ranges"][0]["right"]["preview"], vec!["40"; 16].join(" "));
    assert_eq!(c["left"]["sha256"], bytewhy::digest(&a));
    assert_eq!(c["right"]["sha256"], bytewhy::digest(&b));
    assert_eq!(pair.run(&["--bytes", "--json"], 1).stdout, streamed.stdout);
}

#[test]
fn stream_accepts_files_over_the_default_limit_and_finds_a_late_change() {
    use std::io::{Seek, SeekFrom, Write};
    let pair = Pair::new("large-stream", b"", b"");
    let end = bytewhy::MAX_INPUT as u64 + 37;
    let mut file = fs::File::create(pair.0.join("private-bravo")).unwrap();
    file.seek(SeekFrom::Start(end - 1)).unwrap();
    file.write_all(&[1]).unwrap();
    drop(file);
    let out = pair.run(&["--stream", "--json"], 1);
    let parsed: Value = serde_json::from_slice(&out.stdout).unwrap();
    let c = &parsed["comparisons"][0];
    assert_eq!(c["right"]["size"], end);
    assert_eq!(c["different_bytes"], end);
    assert_eq!(c["range_count"], 1);
    assert_eq!(c["ranges"][0]["right"]["end"], end);
    assert_eq!(c["single_edit"]["length"], end);
    assert_eq!(
        c["right"]["sha256"],
        "3208d1ac5b25397469f2f6230aef90850a905967b44260f8e491c0e1628f02f0"
    );
}

#[test]
fn streaming_keeps_moved_sections_and_code_evidence() {
    let mut a = macho(b"__text", 192);
    let mut b = macho(b"__text", 1024 * 1024 + 200);
    a.resize(2 * 1024 * 1024, 0);
    b.resize(2 * 1024 * 1024, 0);
    let pair = Pair::new("stream-macho", &a, &b);
    let out = pair.run(&["--stream", "--json"], 1);
    let parsed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(parsed["comparisons"][0]["sections"][0]["status"], "moved");
    assert_eq!(
        parsed["comparisons"][0]["sections"][0]["different_bytes"],
        0
    );
}

#[test]
fn late_largest_run_spanning_blocks_is_retained_exactly_once() {
    let block = 256 * 1024;
    let a = vec![0; 3 * block];
    let mut b = a.clone();
    for n in (0..1024).step_by(2) {
        b[n] = 1;
    }
    b[block - 1..2 * block].fill(2);
    b[2 * block + 1] = 3;
    let report = Pair::new("late-boundaries", &a, &b).compare(1);
    assert_eq!(report["range_count"], 514);
    assert_eq!(report["omitted_ranges"], 258);
    assert_eq!(report["different_bytes"], block + 514);
    assert_eq!(report["ranges"][255]["left"]["start"], block - 1);
    assert_eq!(report["ranges"][255]["left"]["end"], 2 * block);
}

#[test]
fn markdown_is_bounded_redacted_and_keeps_the_comparison_exit_status() {
    let a = macho(b"<img>@someone|", 192);
    let mut b = a.clone();
    b[193] = 0;
    let pair = Pair::new("markdown", &a, &b);
    let summary = String::from_utf8(pair.run(&["--markdown"], 1).stdout).unwrap();
    assert!(summary.starts_with("## bytewhy"));
    assert!(summary.contains("Different"));
    assert!(summary.contains("[193, 194)"));
    for private in [
        "private-alpha",
        "<img>",
        "@someone",
        "61 62",
        "private-bravo",
    ] {
        assert!(!summary.contains(private));
    }
    for other in [
        "--json",
        "--html",
        "--paths",
        "--bytes",
        "--require-unchanged-code",
    ] {
        assert!(pair.run(&["--markdown", other], 2).stdout.is_empty());
    }
    fs::write(pair.0.join("private-bravo"), &a).unwrap();
    assert!(
        String::from_utf8(pair.run(&["--markdown"], 0).stdout)
            .unwrap()
            .contains("Identical")
    );
    let big = Pair::new("markdown-many", &[0; 4096], &[0, 1].repeat(2048));
    let text = String::from_utf8(big.run(&["--markdown"], 1).stdout).unwrap();
    assert!(text.contains("1792 omitted"));
    assert!(text.contains("Partial"));
    assert!(text.len() < 2048);
}

#[test]
fn strict_verification_checks_code_independently_of_rebuilt_identity() {
    let a = macho(b"__text", 192);
    let b = macho(b"__text", 200);
    let pair = Pair::new("code-gate", &a, &b);
    let run = |format: &str, right: &str, exit| {
        let out = Command::new(env!("CARGO_BIN_EXE_bytewhy"))
            .current_dir(&pair.0)
            .args([
                "verify",
                "--require-unchanged-code",
                format,
                "--before",
                "private-alpha",
                "private-bravo",
                "--after",
                "fixed",
                right,
            ])
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(exit),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    fs::write(pair.0.join("fixed"), &a).unwrap();
    let text = run("--markdown", "fixed", 0);
    assert!(text.contains("Code gate **passed**"));
    assert!(text.contains("Cleared"));
    assert!(text.contains("unchanged"));
    assert!(!text.contains("private-"));
    let r: Value = serde_json::from_str(&run("--json", "private-bravo", 1)).unwrap();
    assert_eq!(r["verification"]["code_gate"], "passed");
    assert_eq!(r["comparisons"][1]["identical"], false);
    let mut edited = a;
    edited[192] ^= 1;
    fs::write(pair.0.join("fixed"), edited).unwrap();
    let r: Value = serde_json::from_str(&run("--json", "fixed", 1)).unwrap();
    assert_eq!(r["verification"]["code_gate"], "changed");
    assert_eq!(r["comparisons"][1]["identical"], true);
    assert!(run("--markdown", "fixed", 1).contains("Code gate **changed**"));
    assert!(run("--html", "fixed", 1).contains("codeGate"));
}

#[test]
fn report_controls_keep_hex_inspection_opt_in_and_bound_the_preview() {
    let pair = Pair::new("hex-inspection", &[0xaa; 200], &[0xbb; 201]);
    let plain = String::from_utf8(pair.run(&["--html"], 1).stdout).unwrap();
    assert!(plain.contains("id=\"hexInspector\""));
    assert!(plain.contains("id=\"rangeFilter\""));
    assert!(plain.contains("id=\"mapZoom\""));
    assert!(plain.contains("id=\"rangeLink\""));
    assert!(!plain.contains("aa aa aa"));
    let full = pair.run(&["--bytes", "--json"], 1);
    let report: Value = serde_json::from_slice(&full.stdout).unwrap();
    let ranges = &report["comparisons"][0]["ranges"];
    assert_eq!(ranges[0]["left"]["preview"], vec!["aa"; 16].join(" "));
    assert_eq!(ranges[0]["right"]["preview"], vec!["bb"; 16].join(" "));
    assert_eq!(ranges[1]["right"]["preview"], "bb");
    assert!(ranges[1]["left"].is_null());
}
