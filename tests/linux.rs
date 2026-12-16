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
    assert_eq!(c[0]["finding"]["status"], "confirmed");
    assert_eq!(json["experiment"]["unexplained_bytes"], 0);
    assert_eq!(c[2]["dwarf"]["text_identical"], false);
    let impact = &json["experiment"]["mapping_effect"];
    let d = &impact["dwarf"];
    assert_eq!(d["warnings"], serde_json::json!([]));
    assert_eq!(d["text_identical"], true);
    assert_eq!(d["linked_references"], 65);
    assert_eq!(d["references"][0]["section"], ".debug_info");
    let section = |name| {
        impact["sections"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == name)
            .unwrap()
    };
    assert_eq!(section(".debug_info")["different_bytes"], 0);
    assert_eq!(
        section(".rela.debug_info")["different_bytes"],
        d["references"][0]["shifted_bytes"]
    );
    let original = read("alpha/original.o");
    let mapped = read("alpha/mapped.o");
    let table = &section(".debug_str")["right"];
    let covered = (table["start"].as_u64().unwrap() as usize
        ..table["end"].as_u64().unwrap() as usize)
        .filter(|&i| original[i] != mapped[i])
        .count();
    let attribution = &impact["attribution"];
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
        impact["different_bytes"].as_u64().unwrap()
    );
    let rela = attribution["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == ".rela.debug_info")
        .unwrap();
    let first = rela["samples"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["kind"] == "moved_reference")
        .unwrap();
    let field = &first["encodings"][0];
    assert_eq!(field["storage"], "rela_addend");
    let read = |key: &str, bytes: &[u8]| {
        let start = field[key]["start"].as_u64().unwrap() as usize;
        let end = field[key]["end"].as_u64().unwrap() as usize;
        i64::from_le_bytes(bytes[start..end].try_into().unwrap())
    };
    assert_eq!(
        read("right", &mapped) - read("left", &original),
        d["table_delta"]
    );
    let coverage = &json["experiment"]["mapping_attribution"];
    assert_eq!(coverage["string_table_bytes"], covered);
    assert_eq!(
        coverage["reference_bytes"], 0,
        "moved RELA addends are not positional evidence"
    );
    assert_eq!(
        coverage["unexplained_bytes"],
        impact["different_bytes"].as_u64().unwrap() - covered as u64
    );
    for item in d["attributes"]
        .as_array()
        .unwrap()
        .iter()
        .chain(d["references"][0]["samples"].as_array().unwrap())
    {
        for (side, bytes) in [("left", &original), ("right", &mapped)] {
            let loc = &item[side];
            let pos = |v: &Value| v.as_u64().unwrap() as usize;
            let field = pos(&loc["field"]["start"]);
            assert_eq!(&bytes[field..field + 4], &[0; 4]);
            let at = pos(&loc["relocation"]["start"]);
            assert_eq!(pos(&loc["relocation"]["end"]), at + 8);
            let offset = u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap()) as usize;
            assert_eq!(pos(&loc["offset"]), offset);
            assert_eq!(
                pos(&loc["string"]["start"]),
                offset + pos(&section(".debug_str")[side]["start"])
            );
        }
    }
    let matched = bytewhy::compare_bytes(&original, &mapped, bytewhy::Options::default());
    assert_eq!(matched.finding.status, "hypothesis");
    assert_eq!(matched.finding.subject, Some("DW_AT_comp_dir"));
    let rela = section(".rela.debug_info")["left"]["start"]
        .as_u64()
        .unwrap() as usize;
    for delta in [0, 8, 12, 16] {
        let mut bad = original.clone();
        bad[rela + delta..rela + delta + 4].fill(255);
        let pair = bytewhy::compare_bytes(&bad, &mapped, bytewhy::Options::default());
        assert!(!pair.dwarf.unwrap().warnings.is_empty());
        assert!(pair.finding.subject.is_none());
        assert!(!pair.identical);
    }
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("RELA addend ["));
    assert!(text.contains(".debug_str  -"));
    assert!(!text.contains("__debug_str"));
    assert!(text.contains("changed offset bytes"));
    let html = fs::read_to_string(dir.join("report.html")).unwrap();
    assert!(html.contains("RELA addend"));
    fs::remove_dir_all(dir).unwrap();
}
