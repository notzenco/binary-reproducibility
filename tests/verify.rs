use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};

struct Builds(PathBuf);

impl Builds {
    fn new(tag: &str, data: [&[u8]; 4]) -> Self {
        let root =
            std::env::temp_dir().join(format!("bytewhy-verify-{}-{tag}", std::process::id()));
        fs::create_dir(&root).unwrap();
        for (i, bytes) in data.iter().enumerate() {
            fs::write(root.join(format!("private-{i}")), bytes).unwrap();
        }
        Self(root)
    }

    fn run(&self, options: &[&str], status: i32) -> Output {
        let out = Command::new(env!("CARGO_BIN_EXE_bytewhy"))
            .current_dir(&self.0)
            .arg("verify")
            .args(options)
            .args([
                "--before",
                "private-0",
                "private-1",
                "--after",
                "private-2",
                "private-3",
            ])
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

    fn json(&self, status: i32) -> Value {
        let out = self.run(&["--json"], status);
        assert!(!String::from_utf8_lossy(&out.stdout).contains("private-"));
        serde_json::from_slice(&out.stdout).unwrap()
    }
}

impl Drop for Builds {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn separates_surviving_changed_new_and_cleared_mismatches_including_eof() {
    let builds = Builds::new("mixed", [b"abcdEF", b"xyzde", b"abcd", b"axz!"]);
    let report = builds.json(1);
    assert_eq!(report["schema_version"], 1);
    let comparisons = &report["comparisons"];
    assert_eq!(comparisons[0]["id"], "before");
    assert_eq!(comparisons[1]["id"], "after");
    assert_eq!(comparisons[0]["different_bytes"], 5);
    assert_eq!(comparisons[1]["different_bytes"], 3);
    let v = &report["verification"];
    assert_eq!(v["outcome"], "still_different");
    for (name, count, start, end) in [
        ("cleared", 3, 0, 1),
        ("changed", 1, 1, 2),
        ("persisted", 1, 2, 3),
        ("introduced", 1, 3, 4),
    ] {
        assert_eq!(v[name]["bytes"], count);
        assert_eq!(v[name]["ranges"][0]["start"], start);
        assert_eq!(v[name]["ranges"][0]["end"], end);
    }
    assert_eq!(v["cleared"]["ranges"][1]["end"], 6);
    assert_eq!(v["left_code"]["status"], "unavailable");
    assert_eq!(v["right_code"]["status"], "unavailable");
    assert_eq!(fs::read(builds.0.join("private-0")).unwrap(), b"abcdEF");
    let opted = builds.run(&["--json", "--paths", "--bytes"], 1);
    let opted: Value = serde_json::from_slice(&opted.stdout).unwrap();
    assert_eq!(opted["comparisons"][1]["right"]["path"], "private-3");
    assert_eq!(
        opted["comparisons"][0]["ranges"][0]["left"]["preview"],
        "61 62 63"
    );
}

#[test]
fn exit_tracks_after_and_equality_does_not_confirm_causality() {
    for (tag, data, status, outcome) in [
        ("resolved", [b"a", b"b", b"c", b"c"], 0, "resolved"),
        ("same", [b"a", b"a", b"b", b"b"], 0, "identical"),
        ("regressed", [b"a", b"a", b"b", b"c"], 1, "regressed"),
    ] {
        let builds = Builds::new(tag, data.map(|s| s.as_slice()));
        let report = builds.json(status);
        assert_eq!(report["verification"]["outcome"], outcome);
        assert!(!report.to_string().contains("confirmed"));
        assert!(report.get("experiment").is_none());
    }
}

#[test]
fn fragmented_changes_are_counted_even_after_the_report_limit() {
    let a = vec![0; 100_000];
    let b = [0, 1].repeat(50_000);
    let c = [1, 0].repeat(50_000);
    let builds = Builds::new("large", [&a, &b, &a, &c]);
    let report = builds.json(1);
    for name in ["cleared", "introduced"] {
        let group = &report["verification"][name];
        assert_eq!(group["bytes"], 50_000);
        assert_eq!(group["range_count"], 50_000);
        assert_eq!(group["ranges"].as_array().unwrap().len(), 64);
        assert_eq!(group["omitted_ranges"], 49_936);
    }
    assert!(report.to_string().len() < 160_000);
}

#[test]
fn invalid_or_missing_inputs_fail_without_partial_output() {
    let builds = Builds::new("missing", [b"a"; 4]);
    fs::remove_file(builds.0.join("private-3")).unwrap();
    let out = builds.run(&["--json"], 2);
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("after right"));
    for args in [
        vec!["verify", "--before", "a", "b"],
        vec!["verify", "--after", "a", "b", "--after", "c", "d"],
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_bytewhy"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2));
        assert!(out.stdout.is_empty());
    }
}

#[test]
fn explicit_compare_alias_is_equivalent_to_the_original_pair_command() {
    let builds = Builds::new("compare", [b"a", b"b", b"c", b"d"]);
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_bytewhy"))
            .current_dir(&builds.0)
            .args(args)
            .args(["--json", "private-0", "private-1"])
            .output()
            .unwrap()
    };
    let alias = run(&["compare"]);
    assert_eq!(alias.status.code(), Some(1));
    assert_eq!(alias.stdout, run(&[]).stdout);
}

#[test]
fn terminal_and_html_surface_outcomes_limits_and_provenance() {
    let a = vec![0; 200];
    let b = [1, 0].repeat(100);
    let builds = Builds::new("render", [&a, &b, &a, &a]);
    let terminal = String::from_utf8(builds.run(&[], 0).stdout).unwrap();
    assert!(terminal.starts_with("RESOLVED"));
    assert!(terminal.ends_with('\n') && !terminal.ends_with("\n\n"));
    assert!(terminal.contains("100 cleared"));
    assert!(terminal.contains("36 omitted"));
    assert!(terminal.contains("Code A: unavailable"));
    assert!(terminal.contains("Cause unverified"));
    let html = String::from_utf8(builds.run(&["--html"], 0).stdout).unwrap();
    assert!(html.contains("Rebuild verification"));
    assert!(html.contains("Mismatch history"));
    assert!(!html.contains("private-"));
    assert!(!html.contains("innerHTML"));
    assert!(!html.contains("https://"));
    let embedded = html
        .split_once("id=\"report\">")
        .unwrap()
        .1
        .split_once("</script>")
        .unwrap()
        .0;
    assert_eq!(
        serde_json::from_str::<Value>(embedded).unwrap(),
        builds.json(0)
    );
}

#[test]
fn streaming_verification_preserves_history_through_chunk_boundaries() {
    let n = 256 * 1024;
    let mut b = vec![0; n * 3 + 4];
    let mut d = b.clone();
    b[n - 5..n * 3].fill(1);
    d[n + 5..n * 2 + 3].fill(1);
    d[n * 2 + 3..].fill(2);
    let a = vec![0; n * 3 + 4];
    let builds = Builds::new("history-blocks", [&a, &b, &a, &d]);
    let out = builds.run(&["--stream", "--json"], 1);
    let r: Value = serde_json::from_slice(&out.stdout).unwrap();
    let v = &r["verification"];
    assert_eq!(v["cleared"]["bytes"], 10);
    assert_eq!(v["persisted"]["bytes"], n - 2);
    assert_eq!(v["changed"]["bytes"], n - 3);
    assert_eq!(v["introduced"]["bytes"], 4);
    for k in ["cleared", "persisted", "changed", "introduced"] {
        assert_eq!(v[k]["range_count"], 1);
    }
    assert_eq!(
        r,
        serde_json::to_value(bytewhy::verify_bytes(
            [&a, &b],
            [&a, &d],
            bytewhy::Options::default()
        ))
        .unwrap()
    );
}

#[test]
fn missing_code_evidence_fails_only_the_optional_gate() {
    let builds = Builds::new("no-code", [b"a", b"b", b"c", b"c"]);
    assert!(builds.json(0)["verification"].get("code_gate").is_none());
    let strict = builds.run(&["--require-unchanged-code", "--json"], 1);
    let parsed: Value = serde_json::from_slice(&strict.stdout).unwrap();
    assert_eq!(parsed["verification"]["code_gate"], "unavailable");
    let text = String::from_utf8(builds.run(&["--require-unchanged-code"], 1).stdout).unwrap();
    assert!(text.contains("Code gate: unavailable"));
    let markdown = String::from_utf8(builds.run(&["--markdown"], 0).stdout).unwrap();
    assert!(markdown.contains("unavailable"));
    assert!(markdown.contains("Cause unverified"));
    assert!(!markdown.contains("Code gate"));
}
