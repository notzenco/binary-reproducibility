#![cfg(all(target_os = "macos", target_arch = "aarch64"))]

use std::{fs, process::Command};

#[test]
fn two_roots_mapping_and_real_source_edit() {
    let dir = std::env::temp_dir().join(format!("bytewhy-test-{}", std::process::id()));
    assert!(!dir.exists());
    let run = Command::new(env!("CARGO_BIN_EXE_bytewhy"))
        .arg("demo")
        .arg(&dir)
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let read = |name: &str| fs::read(dir.join(name)).unwrap();
    let (left, right) = (read("alpha/original.o"), read("bravo/original.o"));
    assert_ne!(left, right);
    let plain = bytewhy::compare_bytes(&left, &right, bytewhy::Options::default());
    assert_eq!(plain.finding.status, "hypothesis");
    assert_eq!(plain.different_bytes, 5);
    let first = plain.ranges[0].extent();
    assert_eq!(&left[first.start..first.end], b"alpha");
    assert_eq!(&right[first.start..first.end], b"bravo");
    let mapped = read("alpha/mapped.o");
    assert_eq!(mapped, read("bravo/mapped.o"));
    assert_ne!(mapped, read("bravo/changed.o"));
    assert_eq!(read("alpha/fixture.rs"), read("bravo/fixture.rs"));
    assert_ne!(read("bravo/fixture.rs"), read("bravo/changed.rs"));
    let summary = String::from_utf8(run.stdout).unwrap();
    assert!(summary.contains("confirmed"));
    let html = String::from_utf8(read("report.html")).unwrap();
    assert!(!html.contains(dir.to_str().unwrap()));
    assert!(html.contains("__debug_"));
    assert!(html.contains("__text"));
    assert!(html.contains("control"));
    assert!(!read("report.json").is_empty());
    assert!(
        !Command::new(env!("CARGO_BIN_EXE_bytewhy"))
            .arg("demo")
            .arg(&dir)
            .output()
            .unwrap()
            .status
            .success()
    );
    assert_eq!(left, read("alpha/original.o"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn scoped_evidence_and_source_control_are_machine_readable() {
    let dir = std::env::temp_dir().join(format!("bytewhy-evidence-{}", std::process::id()));
    let run = Command::new(env!("CARGO_BIN_EXE_bytewhy"))
        .arg("demo")
        .arg(&dir)
        .output()
        .unwrap();
    assert!(run.status.success());
    let bytes = fs::read(dir.join("report.json")).unwrap();
    let report: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let cases = &report["comparisons"];
    let e = &report["experiment"];
    assert_eq!(cases[0]["finding"]["status"], "confirmed");
    assert_eq!(cases[0]["different_bytes"], e["root_bytes"]);
    assert_eq!(e["unexplained_bytes"], 0);
    assert_eq!(cases[1]["different_bytes"], 0);
    assert_eq!(cases[2]["sections"][0]["name"], "__TEXT,__text");
    assert_ne!(e["source_sha256"], e["changed_source_sha256"]);
    assert!(!report.to_string().contains(dir.to_str().unwrap()));
    assert!(!report.to_string().contains("preview"));
    assert_eq!(run.stdout, fs::read(dir.join("report.txt")).unwrap());
    for (key, build, expected) in [
        (
            "root_matches",
            "original",
            dir.canonicalize()
                .unwrap()
                .join("alpha")
                .display()
                .to_string(),
        ),
        ("mapped_matches", "mapped", "/build".to_owned()),
    ] {
        let data = fs::read(dir.join(format!("alpha/{build}.o"))).unwrap();
        let hits = e[key].as_array().unwrap();
        assert!(!hits.is_empty());
        for hit in hits {
            let start = hit["start"].as_u64().unwrap() as usize;
            let end = hit["end"].as_u64().unwrap() as usize;
            assert_eq!(&data[start..end], expected.as_bytes());
        }
    }
    fs::remove_dir_all(dir).unwrap();
}
