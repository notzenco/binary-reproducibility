use bytewhy::{Options, compare_bytes};
use serde_json::Value;

fn word(d: &mut [u8], at: usize, v: u32) {
    d[at..at + 4].copy_from_slice(&v.to_le_bytes())
}
fn cmp(a: &[u8], b: &[u8]) -> Value {
    let pair = compare_bytes(a, b, Options::default());
    assert_eq!(
        pair.different_bytes,
        a.iter().zip(b).filter(|(a, b)| a != b).count() + a.len().abs_diff(b.len())
    );
    serde_json::to_value(pair).unwrap()
}

fn mach() -> Vec<u8> {
    let mut d = vec![0; 128];
    for (i, x) in [
        (0, 0xfeedfacf),
        (12, 2),
        (16, 2),
        (20, 40),
        (32, 0x1b),
        (36, 24),
        (56, 0x1d),
        (60, 16),
        (64, 96),
        (68, 32),
    ] {
        word(&mut d, i, x)
    }
    d[40..56].copy_from_slice(b"secret UUID data");
    d
}

#[test]
fn uuid_and_opaque_signature_account_for_separate_offsets() {
    let a = mach();
    let mut b = a.clone();
    b[40] ^= 1;
    b[55] ^= 1;
    b[98] = 22;
    b[94] = 3;
    let r = cmp(&a, &b);
    let l = &r["linker"];
    assert_eq!(l["identifier"]["kind"], "LC_UUID");
    assert_eq!(l["identifier"]["status"], "changed");
    assert_eq!(
        l["identifier"]["left"]["span"],
        serde_json::json!({"start":40,"end":56})
    );
    assert_eq!(
        l["identifier"]["left"]["sha256"],
        bytewhy::digest(&a[40..56])
    );
    assert_eq!(l["identifier"]["at_offsets"], 2);
    assert_eq!(l["identifier"]["first_mismatch"], 40);
    assert_eq!(l["signature"]["at_offsets"], 1);
    assert_eq!(l["other_bytes"], 1);
    assert_eq!(l["code_status"], "unavailable");
    assert_ne!(r["finding"]["status"], "confirmed");
    assert!(!r.to_string().contains("secret"));
    assert_eq!(cmp(&a, &a)["linker"]["identifier"]["status"], "equal");
}

#[test]
fn bad_or_ambiguous_commands_do_not_receive_credit() {
    let a = mach();
    for (at, v) in [(64, 48), (64, 127), (68, u32::MAX), (68, 0)] {
        let mut b = a.clone();
        word(&mut b, at, v);
        let r = cmp(&a, &b);
        assert_eq!(r["linker"]["signature"]["status"], "unavailable");
        assert_eq!(r["linker"]["identifier"]["status"], "equal");
        assert_eq!(r["linker"]["other_bytes"], r["different_bytes"]);
    }
    let mut b = a.clone();
    word(&mut b, 56, 0x1b);
    word(&mut b, 60, 24);
    word(&mut b, 20, 48);
    assert_eq!(cmp(&a, &b)["linker"]["identifier"]["status"], "unavailable");
    word(&mut b, 32, 0);
    word(&mut b, 56, 0);
    assert_eq!(cmp(&a, &b)["linker"]["identifier"]["status"], "left_only");
    assert_eq!(cmp(&b, &a)["linker"]["identifier"]["status"], "right_only");
    word(&mut b, 16, 1);
    word(&mut b, 20, 16);
    word(&mut b, 32, 0x1b);
    word(&mut b, 36, 16);
    assert_eq!(cmp(&a, &b)["linker"]["identifier"]["status"], "unavailable");
    assert!(cmp(&a, &a[..35]).get("linker").is_none());
}

#[test]
fn moved_identifier_and_same_id_with_other_edits_preserve_identity_rules() {
    let a = mach();
    let mut b = a.clone();
    b.copy_within(32..56, 48);
    b[32..48].copy_from_slice(&a[56..72]);
    let id = &cmp(&a, &b)["linker"]["identifier"];
    assert_eq!(id["status"], "equal");
    assert_eq!(id["right"]["span"]["start"], 56);
    assert_eq!(id["at_offsets"], 0);
    b[56] ^= 5;
    let r = cmp(&a, &b);
    assert_eq!(r["linker"]["identifier"]["status"], "changed");
    assert_eq!(r["linker"]["other_bytes"], r["different_bytes"]);
    let mut b = a.clone();
    b[88] = 1;
    let r = cmp(&a, &b);
    assert_eq!(r["linker"]["identifier"]["status"], "equal");
    assert_eq!(r["identical"], false);
    assert_eq!(r["linker"]["other_bytes"], 1);
}

// The note has an unrelated section name. The section and segment refer to one payload.
fn elf() -> Vec<u8> {
    let mut d = vec![0; 640];
    d[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    let strings = b"\0.shstrtab\0.tag\0.text\0";
    d[128..128 + strings.len()].copy_from_slice(strings);
    for (at, v) in [
        (16, 3 | 62 << 16),
        (20, 1),
        (32, 64),
        (40, 384),
        (52, 64 | 56 << 16),
        (56, 1 | 64 << 16),
        (60, 4 | 1 << 16),
        (64, 4),
        (72, 160),
        (96, 36),
        (112, 4),
        (448, 1),
        (452, 3),
        (472, 128),
        (480, strings.len() as u32),
        (512, 11),
        (516, 7),
        (536, 160),
        (544, 36),
        (560, 4),
        (576, 16),
        (580, 1),
        (584, 6),
        (600, 272),
        (608, 8),
        (160, 4),
        (164, 20),
        (168, 3),
    ] {
        word(&mut d, at, v)
    }
    d[172..176].copy_from_slice(b"GNU\0");
    d[176..196].copy_from_slice(b"private payload data");
    d
}

#[test]
fn note_is_parsed_by_owner_and_type_and_counted_once() {
    let a = elf();
    let mut b = a.clone();
    b[181] ^= 1;
    let r = cmp(&a, &b);
    let l = &r["linker"];
    assert_eq!(l["identifier"]["kind"], "GNU build ID");
    assert_eq!(l["identifier"]["left"]["source"], "SHT_NOTE + PT_NOTE");
    assert_eq!(l["identifier"]["right"]["span"]["start"], 176);
    assert_eq!(l["identifier"]["first_mismatch"], 181);
    assert_eq!(l["identifier"]["at_offsets"], 1);
    assert_eq!(l["other_bytes"], 0);
    assert_eq!(l["code_status"], "unchanged");
    assert_eq!(r["finding"]["status"], "observation");
    assert!(!r.to_string().contains("private"));
    b[181] ^= 1;
    b[275] = 1;
    let r = cmp(&a, &b);
    assert_eq!(r["linker"]["code_status"], "changed");
    assert_eq!(r["linker"]["identifier"]["status"], "equal");
    assert!(!r["identical"].as_bool().unwrap());
}

#[test]
fn sectionless_elf_preserves_note_evidence_without_code_claims() {
    let mut a = elf();
    word(&mut a, 40, 0);
    word(&mut a, 60, 0);
    a.truncate(240);
    let mut b = a.clone();
    b[182] ^= 4;
    let r = cmp(&a, &b);
    assert_eq!(r["linker"]["identifier"]["left"]["source"], "PT_NOTE");
    assert_eq!(r["linker"]["identifier"]["at_offsets"], 1);
    assert_eq!(r["linker"]["code_status"], "unavailable");
    assert!(r["left"]["warning"].is_string());
    assert_eq!(r["sections"], serde_json::json!([]));
    word(&mut b, 72, u32::MAX);
    assert_eq!(cmp(&a, &b)["linker"]["identifier"]["status"], "unavailable");
}

#[test]
fn unrelated_invalid_oversized_and_duplicate_notes_stay_unattributed() {
    let a = elf();
    for (at, v) in [(168, 1), (172, 0x00444241), (172, 0x41554e47)] {
        let mut b = a.clone();
        word(&mut b, at, v);
        assert_eq!(cmp(&a, &b)["linker"]["identifier"]["status"], "left_only");
    }
    for (at, v) in [
        (160, u32::MAX),
        (164, 0),
        (164, 21),
        (96, 1_048_577),
        (560, 32),
        (72, 272),
    ] {
        let mut b = a.clone();
        word(&mut b, at, v);
        let r = cmp(&a, &b);
        assert_eq!(r["linker"]["identifier"]["status"], "unavailable", "{at}");
        assert_eq!(r["linker"]["other_bytes"], r["different_bytes"]);
    }
    let mut b = a.clone();
    b.copy_within(160..196, 196);
    word(&mut b, 544, 72);
    assert_eq!(cmp(&a, &b)["linker"]["identifier"]["status"], "unavailable");
    word(&mut b, 168, 1);
    word(&mut b, 96, 72);
    assert_eq!(
        cmp(&a, &b)["linker"]["identifier"]["right"]["span"]["start"],
        212
    );
}

#[test]
fn signature_counts_survive_range_truncation() {
    let mut a = mach();
    a.resize(300_000, 0);
    word(&mut a, 64, 280_000);
    let mut b = a.clone();
    for i in (80..2000).step_by(2) {
        b[i] = 1
    }
    b[280_010] = 3;
    let r = cmp(&a, &b);
    assert_eq!(r["linker"]["signature"]["first_mismatch"], 280_010);
    assert_eq!(r["linker"]["signature"]["at_offsets"], 1);
    assert_eq!(r["linker"]["other_bytes"], 960);
    assert!(r["omitted_ranges"].as_u64().unwrap() > 0);
}

#[test]
fn renderers_distinguish_linker_evidence_from_a_cause() {
    let a = mach();
    let mut b = a.clone();
    b[40] ^= 1;
    b[98] = 1;
    let report = bytewhy::Report::pair(compare_bytes(&a, &b, Options::default()));
    let summary = report.markdown();
    let text = report.terminal();
    let html = report.html().unwrap();
    for s in [&text, &summary] {
        assert!(s.contains("LC_UUID changed"));
        assert!(s.contains("LC_CODE_SIGNATURE changed"));
        assert!(s.contains("0 other positions"));
        assert!(!s.contains("confirmed"));
    }
    assert!(text.contains("[40..56)"));
    assert!(!summary.contains(&bytewhy::digest(&a[40..56])));
    for id in ["linkerEvidence", "linkerInspect", "linkerLink"] {
        assert!(html.contains(&format!("id=\"{id}\"")));
    }
    for s in [&text, &summary, &html] {
        assert!(!s.contains("secret UUID"));
    }
    word(&mut b, 68, 0);
    let bad = bytewhy::Report::pair(compare_bytes(&a, &b, Options::default()));
    assert!(bad.terminal().contains("Invalid signature payload bounds"));
    assert!(bad.markdown().contains("Partial"));
}
