//! Fixed linked fixture. Only the parent prefix, then the source, change.
use super::{Artifact, Result};
use bytewhy::{Comparison, Finding, LinkedExperiment, Options, Report, digest};
use std::{fs, ops::Range, path::Path, process::Command};

const SOURCE: &str = include_str!("../../fixture/linked.rs");
const MUSL: &str = "x86_64-unknown-linux-musl";
const PATH: &str = "/usr/bin:/bin";

pub(super) fn driver(compiler: &Path, host: &str, target: &str) -> Result<String> {
    let mut cmd = if target == MUSL {
        let sysroot = compiler
            .parent()
            .and_then(Path::parent)
            .ok_or("missing compiler directory")?;
        let mut c = Command::new(sysroot.join("lib/rustlib").join(host).join("bin/rust-lld"));
        c.args(["-flavor", "gnu"]);
        c
    } else if host == target && (target == "aarch64-apple-darwin" || target.ends_with("-linux-gnu"))
    {
        Command::new("cc")
    } else {
        return Err("linked demo requires native Apple Silicon macOS, native GNU Linux or the x86_64-unknown-linux-musl target".into());
    };
    let info = cmd
        .env_clear()
        .env("PATH", PATH)
        .arg("--version")
        .output()?;
    if !info.status.success() {
        return Err("linked demo requires a local link driver".into());
    }
    let text = String::from_utf8(info.stdout)?;
    let version = text
        .lines()
        .next()
        .ok_or("link driver version unavailable")?;
    Ok(version.split(" (https://").next().unwrap().to_owned())
}

fn build(compiler: &Path, flags: &[&str], root: &Path, name: &str) -> Result<Artifact> {
    let mapping = if name == "original" {
        format!(
            "--remap-path-prefix={}=/src",
            root.parent().unwrap().display()
        )
    } else {
        format!("--remap-path-prefix={}=/src/build", root.display())
    };
    let result = Command::new(compiler)
        .env_clear()
        .env("PATH", PATH)
        .current_dir(root)
        .args(flags)
        .arg(mapping)
        .args(["-o", "meter"])
        .arg(root.join("linked.rs"))
        .output()?;
    if !result.status.success() {
        return Err(format!(
            "linked fixture {name} failed: {}",
            String::from_utf8_lossy(&result.stderr)
        )
        .into());
    }
    let path = root.join(name);
    fs::rename(root.join("meter"), &path)?;
    Ok(Artifact {
        bytes: fs::read(&path)?,
        path,
    })
}

// Only accept unique, complete source locations in the same data section.
fn location(
    pair: &Comparison,
    a: &Artifact,
    b: &Artifact,
    expected: [&[u8]; 2],
) -> Option<Range<usize>> {
    let [l, r] = expected;
    let locate = |artifact: &Artifact, needle: &[u8]| {
        let mut hits = artifact
            .bytes
            .windows(needle.len())
            .enumerate()
            .filter(|(_, s)| *s == needle);
        let start = hits.next()?.0;
        hits.next().is_none().then_some(start..start + needle.len())
    };
    let x = locate(a, l)?;
    let y = locate(b, r)?;
    if x != y {
        return None;
    }
    pair.sections
        .iter()
        .any(|s| {
            s.kind == "other"
                && [&s.left, &s.right].iter().all(|side| {
                    side.as_ref()
                        .is_some_and(|range| range.start <= x.start && x.end <= range.end)
                })
        })
        .then_some(x)
}

pub(super) fn run(
    dir: &Path,
    compiler: &Path,
    details: String,
    target: &'static str,
    driver: String,
    opts: Options,
) -> Result<Report> {
    let mut flags = vec![
        "--crate-name",
        "meter",
        "--edition",
        "2024",
        "--target",
        target,
        "-Cdebuginfo=0",
        "-Copt-level=1",
        "-Ccodegen-units=1",
        "-Cpanic=abort",
    ];
    if target == MUSL {
        flags.extend([
            "-Cstrip=symbols",
            "-Clinker=rust-lld",
            "-Clink-arg=--build-id=sha1",
        ]);
    } else {
        flags.push("-Clinker=cc");
        if target.ends_with("-linux-gnu") {
            flags.push("-Clink-arg=-Wl,--build-id=sha1");
        }
    }
    let a = dir.join("alpha");
    let b = dir.join("bravo");
    for root in [&a, &b] {
        fs::create_dir(root)?;
        fs::write(root.join("linked.rs"), SOURCE)?;
    }
    let left = build(compiler, &flags, &a, "original")?;
    let right = build(compiler, &flags, &b, "original")?;
    let fixed_a = build(compiler, &flags, &a, "mapped")?;
    let fixed_b = build(compiler, &flags, &b, "mapped")?;
    let edited = SOURCE.replacen("{ 4 }", "{ 6 }", 1);
    if edited == SOURCE {
        return Err("linked fixture is missing its control expression".into());
    }
    fs::write(b.join("linked.rs"), &edited)?;
    let changed = build(compiler, &flags, &b, "changed");
    fs::rename(b.join("linked.rs"), b.join("changed.rs"))?;
    fs::write(b.join("linked.rs"), SOURCE)?;

    let mut original = left.compare(&right, "original", opts);
    let mapped = fixed_a.compare(&fixed_b, "mapped", opts);
    let mut control = fixed_b.compare(&changed?, "control", opts);
    let original_path = location(
        &original,
        &left,
        &right,
        [b"/src/alpha/linked.rs", b"/src/bravo/linked.rs"],
    );
    let mapped_path = location(&mapped, &fixed_a, &fixed_b, [b"/src/build/linked.rs"; 2]);
    let root_bytes = original_path.as_ref().map_or(0, |r| {
        left.bytes[r.clone()]
            .iter()
            .zip(&right.bytes[r.clone()])
            .filter(|(x, y)| x != y)
            .count()
    });
    let other = original
        .linker
        .as_ref()
        .map_or(original.different_bytes, |l| l.other_bytes);
    let confirmed = root_bytes > 0 && mapped.identical && mapped_path.is_some();
    let unexplained_bytes = if confirmed {
        other.saturating_sub(root_bytes)
    } else {
        other
    };
    original.finding = if confirmed {
        Finding::new(
            "confirmed",
            format!(
                "The embedded file!() paths differ at {root_bytes} positions. Mapping both roots to /src/build made the executables byte-identical. Linker fields are counted separately."
            ),
        )
    } else {
        Finding::new(
            "unexplained",
            "The path check was inconclusive. Inspect both embedded paths and the rebuilt bytes.",
        )
    };
    let change = "In bravo, change tab width from 4 to 6 in linked.rs with the same mapping.";
    control.finding = if control
        .linker
        .as_ref()
        .is_some_and(|l| l.code_status == "changed")
    {
        Finding::new(
            "confirmed",
            format!("{change} The edit changed executable section bytes."),
        )
    } else {
        Finding::new(
            "observation",
            "The control did not establish an executable section change.",
        )
    };
    Ok(Report {
        tool_version: env!("CARGO_PKG_VERSION"),
        schema_version: 1,
        comparisons: vec![original, mapped, control],
        experiment: None,
        verification: None,
        linked_experiment: Some(LinkedExperiment {
            compiler: details,
            target,
            driver,
            flags,
            source_sha256: digest(SOURCE.as_bytes()),
            changed_source_sha256: digest(edited.as_bytes()),
            original_mapping: "--remap-path-prefix=<parent>=/src",
            mapping: "--remap-path-prefix=<root>=/src/build",
            change,
            original_path,
            mapped_path,
            root_bytes,
            unexplained_bytes,
        }),
    })
}
