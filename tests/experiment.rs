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

#[test]
fn the_same_root_before_and_after_mapping_has_structural_evidence() {
    let dir = std::env::temp_dir().join(format!("bytewhy-effect-{}", std::process::id()));
    let run = Command::new(env!("CARGO_BIN_EXE_bytewhy"))
        .arg("demo")
        .arg(&dir)
        .output()
        .unwrap();
    assert!(run.status.success());
    let r: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.join("report.json")).unwrap()).unwrap();
    let effect = &r["experiment"]["mapping_effect"];
    let d = &effect["dwarf"];
    assert_eq!(effect["id"], "impact");
    assert_eq!(r["comparisons"].as_array().unwrap().len(), 3);
    assert_eq!(
        effect["left"]["sha256"],
        r["comparisons"][0]["left"]["sha256"]
    );
    assert_eq!(
        effect["right"]["sha256"],
        r["comparisons"][1]["left"]["sha256"]
    );
    assert_eq!(d["text_identical"], true);
    assert_eq!(d["moved_unchanged"], 3);
    let delta = 6 - dir.canonicalize().unwrap().join("alpha").as_os_str().len() as i64;
    assert_eq!(d["table_delta"], delta);
    assert_eq!(d["warnings"], serde_json::json!([]));
    let a = fs::read(dir.join("alpha/original.o")).unwrap();
    let b = fs::read(dir.join("alpha/mapped.o")).unwrap();
    let groups = d["references"].as_array().unwrap();
    assert_eq!(groups.len(), 4);
    let attribution = &effect["attribution"];
    let totals = &attribution["totals"];
    assert!(totals["intact_move"].as_u64().is_some_and(|n| n > 0));
    assert!(totals["shifted_match"].as_u64().is_some_and(|n| n > 0));
    assert!(totals["moved_reference"].as_u64().is_some_and(|n| n > 0));
    assert_eq!(totals["unresolved"], attribution["outside_overlap"]);
    assert_eq!(totals["content"], 0);
    assert_eq!(
        totals
            .as_object()
            .unwrap()
            .values()
            .map(|n| n.as_u64().unwrap())
            .sum::<u64>(),
        effect["different_bytes"].as_u64().unwrap()
    );
    let coverage = &r["experiment"]["mapping_attribution"];
    let mut counts = [0usize; 3];
    for offset in 0..a.len().max(b.len()) {
        if a.get(offset) == b.get(offset) {
            continue;
        }
        let category = ["__DWARF,__debug_str", "__DWARF,__debug_info"]
            .iter()
            .position(|name| {
                let section = effect["sections"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|s| s["name"] == *name)
                    .unwrap();
                ["left", "right"].iter().all(|side| {
                    let span = &section[side];
                    (span["start"].as_u64().unwrap()..span["end"].as_u64().unwrap())
                        .contains(&(offset as u64))
                })
            })
            .unwrap_or(2);
        counts[category] += 1;
    }
    assert!(counts.iter().all(|n| *n > 0));
    assert_eq!(coverage["string_table_bytes"], counts[0]);
    assert_eq!(coverage["reference_bytes"], counts[1]);
    assert_eq!(coverage["unexplained_bytes"], counts[2]);
    let mut linked = 0;
    for group in groups {
        assert_eq!(group["shifted"], group["linked"]);
        linked += group["linked"].as_u64().unwrap();
        let section = effect["sections"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == group["section"])
            .unwrap();
        assert_eq!(section["different_bytes"], group["shifted_bytes"]);
        for sample in group["samples"].as_array().unwrap() {
            let resolve = |side: &str, data: &[u8]| {
                let p = &sample[side];
                let at = p["field"]["start"].as_u64().unwrap() as usize;
                let off = u32::from_le_bytes(data[at..at + 4].try_into().unwrap()) as usize;
                assert_eq!(p["offset"], off);
                let start = p["string"]["start"].as_u64().unwrap() as usize;
                let end = p["string"]["end"].as_u64().unwrap() as usize;
                assert_eq!(data[end], 0);
                let str_section = effect["sections"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|s| s["name"] == "__DWARF,__debug_str")
                    .unwrap();
                assert_eq!(
                    start,
                    str_section[side]["start"].as_u64().unwrap() as usize + off
                );
                data[start..end].to_vec()
            };
            assert_eq!(resolve("left", &a), resolve("right", &b));
        }
    }
    assert_eq!(d["linked_references"], linked);
    assert_eq!(linked, 101);
    assert!(
        String::from_utf8(run.stdout)
            .unwrap()
            .contains("DW_AT_comp_dir")
    );
    assert!(!r.to_string().contains(dir.to_str().unwrap()));
    fs::remove_dir_all(dir).unwrap();
}
