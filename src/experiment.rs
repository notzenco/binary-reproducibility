//! The only build entry point. No filenames, commands or flags come from an artifact.
use bytewhy::{Comparison, Experiment, Finding, Options, Report, compare_files, digest};
use std::{
    error::Error,
    fs,
    ops::Range,
    path::{Path, PathBuf},
    process::Command,
};

const SOURCE: &str = include_str!("../fixture/fixture.rs");
const TARGET: &str = "aarch64-apple-darwin";
const RELEASE: &str = "1.100.0";
const COMMIT: &str = "0ef1bc386059596dada8fb65b50425aab2ea637a";
const FLAGS: &[&str] = &[
    "--crate-name",
    "meter",
    "--crate-type",
    "lib",
    "--edition",
    "2024",
    "--emit",
    "obj",
    "--target",
    TARGET,
    "-Cdebuginfo=2",
    "-Copt-level=1",
    "-Ccodegen-units=1",
    "-Cpanic=abort",
];
type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn pinned_compiler() -> Result<(PathBuf, String)> {
    let found = Command::new("rustup")
        .args(["which", "--toolchain", RELEASE, "rustc"])
        .output()?;
    if !found.status.success() {
        return Err("the demo requires a local Rust 1.100.0 installation".into());
    }
    let compiler = PathBuf::from(String::from_utf8(found.stdout)?.trim());
    let version = Command::new(&compiler).env_clear().arg("-vV").output()?;
    let details = String::from_utf8(version.stdout)?;
    if !version.status.success()
        || !details.lines().any(|s| s == format!("host: {TARGET}"))
        || !details
            .lines()
            .any(|s| s == format!("commit-hash: {COMMIT}"))
        || !details.lines().any(|s| s == format!("release: {RELEASE}"))
    {
        return Err("the demo requires rustc 1.100.0 on aarch64-apple-darwin".into());
    }
    Ok((compiler, details.trim().into()))
}

fn build(compiler: &Path, root: &Path, name: &str, map: bool) -> Result<PathBuf> {
    let mut command = Command::new(compiler);
    command.env_clear().current_dir(root).args(FLAGS);
    if map {
        command.arg(format!("--remap-path-prefix={}=/build", root.display()));
    }
    let out = command.args(["-o", "meter.o", "fixture.rs"]).output()?;
    if !out.status.success() {
        return Err(format!(
            "fixture {name} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        )
        .into());
    }
    let artifact = root.join(name);
    fs::rename(root.join("meter.o"), &artifact)?;
    Ok(artifact)
}

pub fn run(dir: &Path, opts: Options) -> Result<Report> {
    let (compiler, details) = pinned_compiler()?;
    fs::create_dir(dir)
        .map_err(|e| format!("demo needs a new directory under an existing parent: {e}"))?;
    let dir = dir.canonicalize()?;
    if dir.to_str().is_none() {
        return Err("demo needs a UTF-8 directory".into());
    }
    let a = dir.join("alpha");
    let b = dir.join("bravo");
    for root in [&a, &b] {
        fs::create_dir(root)?;
        fs::write(root.join("fixture.rs"), SOURCE)?;
    }
    let original_a = build(&compiler, &a, "original.o", false)?;
    let original_b = build(&compiler, &b, "original.o", false)?;
    let mapped_a = build(&compiler, &a, "mapped.o", true)?;
    let mapped_b = build(&compiler, &b, "mapped.o", true)?;

    // Change only source bytes. Retain the same file name, root and compiler arguments.
    let edited = SOURCE.replacen("{ 4 }", "{ 6 }", 1);
    if SOURCE == edited {
        return Err("expected tab-width expression is missing".into());
    }
    fs::write(b.join("fixture.rs"), &edited)?;
    let changed = build(&compiler, &b, "changed.o", true);
    fs::rename(b.join("fixture.rs"), b.join("changed.rs"))?;
    fs::write(b.join("fixture.rs"), SOURCE)?;

    let mut original = compare_files(&original_a, &original_b, opts)?;
    let mut mapped = compare_files(&mapped_a, &mapped_b, opts)?;
    let mut control = compare_files(&mapped_b, &changed?, opts)?;
    original.id = "original";
    mapped.id = "mapped";
    control.id = "control";
    let root_matches = matches_in_debug(
        &original,
        &fs::read(&original_a)?,
        &fs::read(&original_b)?,
        a.as_os_str().as_encoded_bytes(),
        b.as_os_str().as_encoded_bytes(),
    );
    let mapped_matches = matches_in_debug(
        &mapped,
        &fs::read(&mapped_a)?,
        &fs::read(&mapped_b)?,
        b"/build",
        b"/build",
    );
    let (finding, root_bytes, unexplained_bytes) =
        attribute(&original, &mapped, &root_matches, &mapped_matches);
    original.finding = finding;
    if !mapped.identical {
        mapped.finding = Finding::new(
            "unexplained",
            "Differences remain in the original bytes of the remapped objects. Inspect the ranges below.",
        );
    }
    let change = "In bravo, change tab width from 4 to 6 in fixture.rs with the same mapping.";
    control.finding = if control.identical {
        Finding::new(
            "observation",
            "The source edit did not change the object. This control failed to detect the edit.",
        )
    } else {
        Finding::new(
            "confirmed",
            format!("{change} The edited source produced a different object."),
        )
    };
    let experiment = Experiment {
        compiler: details,
        target: TARGET,
        flags: FLAGS.to_vec(),
        mapping: "--remap-path-prefix=<root>=/build",
        source_sha256: digest(SOURCE.as_bytes()),
        changed_source_sha256: digest(edited.as_bytes()),
        change,
        root_matches,
        mapped_matches,
        root_bytes,
        unexplained_bytes,
    };
    let report = Report {
        schema_version: 1,
        comparisons: vec![original, mapped, control],
        experiment: Some(experiment),
    };
    fs::write(dir.join("report.json"), report.json()?)?;
    fs::write(dir.join("report.html"), report.html()?)?;
    fs::write(dir.join("report.txt"), report.terminal())?;
    Ok(report)
}

fn attribute(
    original: &Comparison,
    mapped: &Comparison,
    root_matches: &[Range<usize>],
    mapped_matches: &[Range<usize>],
) -> (Finding, usize, usize) {
    let root_bytes = root_matches
        .iter()
        .map(|r| {
            original
                .ranges
                .iter()
                .map(|d| {
                    let s = d.extent();
                    s.end.min(r.end).saturating_sub(s.start.max(r.start))
                })
                .sum::<usize>()
        })
        .sum::<usize>();
    let confirmed = root_bytes > 0
        && original.omitted_ranges == 0
        && mapped.identical
        && !mapped_matches.is_empty();
    let unexplained_bytes = original.different_bytes - if confirmed { root_bytes } else { 0 };
    let finding = if confirmed {
        let summary = if unexplained_bytes == 0 {
            format!(
                "The build roots account for all {root_bytes} differing bytes in debug data. Mapping both roots to /build made the rebuilt files byte-identical."
            )
        } else {
            format!(
                "The root strings in debug data account for {root_bytes} B. Mapping both roots to /build produced byte-identical files. Differences outside those strings ({unexplained_bytes} B) remain unexplained."
            )
        };
        Finding::new("confirmed", summary)
    } else {
        Finding::new(
            "unexplained",
            format!(
                "The root check was inconclusive. {root_bytes} observed differences overlap root strings. {} differing bytes remain after mapping.",
                mapped.different_bytes
            ),
        )
    };
    (finding, root_bytes, unexplained_bytes)
}

// Require the entire expected strings at corresponding offsets in a matched debug
// section. An isolated occurrence of either five-letter directory name is insufficient.
fn matches_in_debug(
    pair: &Comparison,
    a: &[u8],
    b: &[u8],
    x: &[u8],
    y: &[u8],
) -> Vec<Range<usize>> {
    let mut matches = Vec::new();
    for section in &pair.sections {
        if !section.name.starts_with("__DWARF,") {
            continue;
        }
        let (Some(l), Some(r)) = (&section.left, &section.right) else {
            continue;
        };
        let mut offset = l.start.max(r.start);
        while offset + x.len() <= l.end && offset + y.len() <= r.end {
            if a[offset..].starts_with(x) && b[offset..].starts_with(y) {
                matches.push(offset..offset + x.len());
                offset += x.len();
            } else {
                offset += 1
            }
        }
    }
    matches
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytewhy::compare_bytes;

    #[test]
    fn unexplained_bytes_survive_a_partial_explanation() {
        let before = compare_bytes(b"A-abc", b"B-xyz", Options::default());
        let identical = compare_bytes(b"fixed", b"fixed", Options::default());
        let residual = compare_bytes(b"fixed", b"fixEd", Options::default());
        let roots = vec![2..5, 6..9];
        let mapped = vec![0..2, 3..5];
        let (finding, covered, left) = attribute(&before, &identical, &roots, &mapped);
        assert_eq!(finding.status, "confirmed");
        assert_eq!((covered, left), (3, 1));
        for (after, hits) in [(&residual, mapped.as_slice()), (&identical, &[][..])] {
            let (finding, _, left) = attribute(&before, after, &roots, hits);
            assert_eq!(finding.status, "unexplained");
            assert_eq!(left, 4);
        }
    }
}
