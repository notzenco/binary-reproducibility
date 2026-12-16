use serde_json::Value;
use std::{fs, path::Path, process::Command};

fn linked(target: &str, kind: &str) {
    let dir = std::env::temp_dir().join(format!("bytewhy-linked-{target}-{}", std::process::id()));
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_bytewhy"))
            .args(["demo", "--linked", "--target", target])
            .arg(&dir)
            .output()
            .unwrap()
    };
    let out = run();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let read = |name: &str| fs::read(dir.join(name)).unwrap();
    let report: Value = serde_json::from_slice(&read("report.json")).unwrap();
    let pairs = &report["comparisons"];
    let e = &report["linked_experiment"];
    let link = &pairs[0]["linker"];
    assert_eq!(link["identifier"]["kind"], kind);
    assert_eq!(link["identifier"]["status"], "changed");
    assert_eq!(link["code_status"], "unchanged");
    assert_eq!(link["other_bytes"], 5);
    assert_eq!(e["root_bytes"], 5);
    assert_eq!(e["unexplained_bytes"], 0);
    assert_eq!(pairs[0]["finding"]["status"], "confirmed");
    assert_eq!(pairs[1]["linker"]["identifier"]["status"], "equal");
    assert_eq!(pairs[1]["identical"], true);
    assert_eq!(pairs[2]["linker"]["code_status"], "changed");
    assert_eq!(pairs[2]["identical"], false);
    assert_eq!(read("alpha/mapped"), read("bravo/mapped"));
    assert_ne!(read("bravo/mapped"), read("bravo/changed"));
    assert_eq!(out.stdout, read("report.txt"));
    assert_eq!(e["target"], target);
    for p in ["report.json", "report.html", "report.txt"] {
        let body = String::from_utf8(read(p)).unwrap();
        assert!(!body.contains(dir.canonicalize().unwrap().to_str().unwrap()));
    }
    assert!(!run().status.success());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn linked_elf_build_ids_follow_the_rebuild() {
    let triple = "x86_64-unknown-linux-musl";
    let dir = Command::new("rustc")
        .args(["--target", triple, "--print", "target-libdir"])
        .output()
        .unwrap();
    if Path::new(String::from_utf8_lossy(&dir.stdout).trim()).is_dir() {
        linked(triple, "GNU build ID");
    }
}

#[test]
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn linked_mach_uuids_follow_the_rebuild() {
    linked("aarch64-apple-darwin", "LC_UUID");
}
