use serde_json::Value;
use std::{fs, process::Command};

#[test]
fn only_fixed_demo_targets_are_allowed() {
    let dir = std::env::temp_dir().join(format!("bytewhy-unsupported-{}", std::process::id()));
    let out = Command::new(env!("CARGO_BIN_EXE_bytewhy"))
        .args(["demo", "--target", "./other.json"])
        .arg(&dir)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(!dir.exists());
    assert!(String::from_utf8_lossy(&out.stderr).contains("unsupported demo target"));
}

#[test]
fn linux_fixture_checks_the_two_roots_and_the_source_change() {
    let target = "x86_64-unknown-linux-musl";
    let installed = Command::new("rustup")
        .args(["target", "list", "--installed", "--toolchain", "1.100.0"])
        .output();
    if !installed.is_ok_and(|o| {
        o.status.success()
            && String::from_utf8_lossy(&o.stdout)
                .lines()
                .any(|x| x == target)
    }) {
        eprintln!("Linux fixture requires the pinned x86_64-unknown-linux-musl target");
        return;
    }
    let dir = std::env::temp_dir().join(format!("bytewhy-linux-{}", std::process::id()));
    let out = Command::new(env!("CARGO_BIN_EXE_bytewhy"))
        .args(["demo", "--target", target])
        .arg(&dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let read = |path: &str| fs::read(dir.join(path)).unwrap();
    let json: Value = serde_json::from_slice(&read("report.json")).unwrap();
    let c = &json["comparisons"];
    assert_eq!(json["experiment"]["target"], target);
    assert_eq!(c[0]["left"]["format"], "ELF 64");
    assert_eq!(c[0]["different_bytes"], 5);
    assert_eq!(c[0]["ranges"][0]["left"]["region"], ".debug_str");
    assert_eq!(c[1]["identical"], true);
    assert_eq!(read("alpha/mapped.o"), read("bravo/mapped.o"));
    assert_ne!(read("bravo/mapped.o"), read("bravo/changed.o"));
    assert!(
        c[2]["sections"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["name"].as_str().unwrap().starts_with(".text") && s["different_bytes"] != 0)
    );
    assert!(!json.to_string().contains(dir.to_str().unwrap()));
    fs::remove_dir_all(dir).unwrap();
}
