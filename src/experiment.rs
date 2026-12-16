//! The only build entry point. No filenames, commands or flags come from an artifact.
mod linked;
use bytewhy::{Comparison, Experiment, Finding, Options, Report, compare_bytes, digest};
use std::{
    error::Error,
    fs,
    ops::Range,
    path::{Path, PathBuf},
    process::Command,
};

const SOURCE: &str = include_str!("../fixture/fixture.rs");
const TARGETS: &[&str] = &[
    "aarch64-apple-darwin",
    "x86_64-unknown-linux-musl",
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "aarch64-unknown-linux-musl",
];
const RELEASE: &str = "1.100.0";
const COMMIT: &str = "0ef1bc386059596dada8fb65b50425aab2ea637a";
fn flags(target: &'static str) -> Vec<&'static str> {
    vec![
        "--crate-name",
        "meter",
        "--crate-type",
        "lib",
        "--edition",
        "2024",
        "--emit",
        "obj",
        "--target",
        target,
        "-Cdebuginfo=2",
        "-Copt-level=1",
        "-Ccodegen-units=1",
        "-Cpanic=abort",
    ]
}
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
        || !details
            .lines()
            .any(|s| s == format!("commit-hash: {COMMIT}"))
        || !details.lines().any(|s| s == format!("release: {RELEASE}"))
    {
        return Err("the demo requires the pinned rustc 1.100.0 build".into());
    }
    Ok((compiler, details.trim().into()))
}

struct Artifact {
    path: PathBuf,
    bytes: Vec<u8>,
}

impl Artifact {
    fn compare(&self, other: &Self, id: &'static str, opts: Options) -> Comparison {
        let mut pair = compare_bytes(&self.bytes, &other.bytes, opts);
        pair.id = id;
        if opts.paths {
            pair.left.path = Some(self.path.display().to_string());
            pair.right.path = Some(other.path.display().to_string());
        }
        pair
    }
}

fn build(compiler: &Path, flags: &[&str], root: &Path, name: &str, map: bool) -> Result<Artifact> {
    let mut command = Command::new(compiler);
    command.env_clear().current_dir(root).args(flags);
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
    Ok(Artifact {
        bytes: fs::read(&artifact)?,
        path: artifact,
    })
}

pub fn run(dir: &Path, requested: Option<&str>, opts: Options, linked: bool) -> Result<Report> {
    let (compiler, details) = pinned_compiler()?;
    let host = details
        .lines()
        .find_map(|s| s.strip_prefix("host: "))
        .ok_or("rustc host missing")?;
    let target = TARGETS
        .iter()
        .copied()
        .find(|&s| s == requested.unwrap_or(host))
        .ok_or("unsupported demo target")?;
    let libdir = Command::new(&compiler)
        .env_clear()
        .args(["--print", "target-libdir", "--target", target])
        .output()?;
    if !libdir.status.success() || !Path::new(String::from_utf8(libdir.stdout)?.trim()).is_dir() {
        return Err(format!(
            "demo requires the locally installed {target} target for Rust {RELEASE}"
        )
        .into());
    }
    let driver = linked
        .then(|| linked::driver(&compiler, host, target))
        .transpose()?;
    fs::create_dir(dir)
        .map_err(|e| format!("demo needs a new directory under an existing parent: {e}"))?;
    let dir = dir.canonicalize()?;
    if dir.to_str().is_none() {
        return Err("demo needs a UTF-8 directory".into());
    }
    let report = match driver {
        Some(driver) => linked::run(&dir, &compiler, details, target, driver, opts)?,
        None => objects(&dir, &compiler, details, target, opts)?,
    };
    fs::write(dir.join("report.json"), report.json()?)?;
    fs::write(dir.join("report.html"), report.html()?)?;
    fs::write(dir.join("report.txt"), report.terminal())?;
    Ok(report)
}

fn objects(
    dir: &Path,
    compiler: &Path,
    details: String,
    target: &'static str,
    opts: Options,
) -> Result<Report> {
    let flags = flags(target);
    let a = dir.join("alpha");
    let b = dir.join("bravo");
    for root in [&a, &b] {
        fs::create_dir(root)?;
        fs::write(root.join("fixture.rs"), SOURCE)?;
    }
    let original_a = build(compiler, &flags, &a, "original.o", false)?;
    let original_b = build(compiler, &flags, &b, "original.o", false)?;
    let mapped_a = build(compiler, &flags, &a, "mapped.o", true)?;
    let mapped_b = build(compiler, &flags, &b, "mapped.o", true)?;

    // Change only source bytes. Retain the same file name, root and compiler arguments.
    let edited = SOURCE.replacen("{ 4 }", "{ 6 }", 1);
    if SOURCE == edited {
        return Err("expected tab-width expression is missing".into());
    }
    fs::write(b.join("fixture.rs"), &edited)?;
    let changed = build(compiler, &flags, &b, "changed.o", true);
    fs::rename(b.join("fixture.rs"), b.join("changed.rs"))?;
    fs::write(b.join("fixture.rs"), SOURCE)?;

    let mut original = original_a.compare(&original_b, "original", opts);
    let mut mapped = mapped_a.compare(&mapped_b, "mapped", opts);
    let mut control = mapped_b.compare(&changed?, "control", opts);
    let mut mapping_effect = original_a.compare(&mapped_a, "impact", opts);
    let root_matches = matches_in_debug(
        &original,
        &original_a.bytes,
        &original_b.bytes,
        a.as_os_str().as_encoded_bytes(),
        b.as_os_str().as_encoded_bytes(),
    );
    let mapped_matches = matches_in_debug(
        &mapped,
        &mapped_a.bytes,
        &mapped_b.bytes,
        b"/build",
        b"/build",
    );
    let (finding, root_bytes, unexplained_bytes) =
        attribute(&original, &mapped, &root_matches, &mapped_matches);
    if finding.status == "confirmed" {
        let evidence = mapping_effect.dwarf.as_ref();
        if let Some(d) = evidence
            && let Some(delta) = d.table_delta
        {
            mapping_effect.finding = Finding::new(
                "observation",
                format!(
                    "Only the path mapping changed. Replacing DW_AT_comp_dir reproduces the entire debug string table ({delta:+} B). {} references shifted with it. Other file differences require separate evidence.",
                    d.linked_references
                ),
            );
        }
    }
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
    let mapping_attribution = mapping_coverage(
        &mapping_effect,
        original.finding.status == "confirmed",
        &root_matches,
        &mapped_matches,
    );
    let experiment = Experiment {
        mapping_effect,
        mapping_attribution,
        compiler: details,
        target,
        flags,
        mapping: "--remap-path-prefix=<root>=/build",
        source_sha256: digest(SOURCE.as_bytes()),
        changed_source_sha256: digest(edited.as_bytes()),
        change,
        root_matches,
        mapped_matches,
        root_bytes,
        unexplained_bytes,
    };
    Ok(Report {
        tool_version: env!("CARGO_PKG_VERSION"),
        schema_version: 1,
        comparisons: vec![original, mapped, control],
        experiment: Some(experiment),
        linked_experiment: None,
        verification: None,
    })
}

fn mapping_coverage(
    effect: &Comparison,
    confirmed: bool,
    roots: &[Range<usize>],
    mapped: &[Range<usize>],
) -> bytewhy::MappingAttribution {
    let mut result = bytewhy::MappingAttribution {
        string_table_bytes: 0,
        reference_bytes: 0,
        unexplained_bytes: effect.different_bytes,
    };
    let Some(d) = &effect.dwarf else {
        return result;
    };
    if !confirmed
        || !d.attributes.iter().any(|a| {
            a.name == "DW_AT_comp_dir"
                && Some(a.unit) == d.table_unit
                && roots.contains(&a.left.string)
                && mapped.contains(&a.right.string)
        })
    {
        return result;
    }
    // With equal starts, section-relative mismatches in the shared extent
    // are also file-offset mismatches. The unequal tails can overlap other data.
    if let Some(table) = effect
        .sections
        .iter()
        .find(|s| matches!(s.name.as_str(), ".debug_str" | "__DWARF,__debug_str"))
        && let (Some(a), Some(b)) = (&table.left, &table.right)
        && a.start == b.start
    {
        result.string_table_bytes = table.different_bytes - a.len().abs_diff(b.len());
    }
    result.reference_bytes = d.references.iter().map(|g| g.linked_file_bytes).sum();
    result.unexplained_bytes -= result.string_table_bytes + result.reference_bytes;
    result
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
                "The build roots in DW_AT_comp_dir account for all {root_bytes} differing bytes. Mapping both roots to /build made the rebuilt files byte-identical."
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

// Only the resolved compilation directory counts. Matching text elsewhere
// in debug data is insufficient, even when it contains the entire path.
fn matches_in_debug(
    pair: &Comparison,
    a: &[u8],
    b: &[u8],
    x: &[u8],
    y: &[u8],
) -> Vec<Range<usize>> {
    let Some(d) = &pair.dwarf else { return vec![] };
    let mut hits = Vec::new();
    for attr in &d.attributes {
        let range = &attr.left.string;
        if attr.name == "DW_AT_comp_dir"
            && *range == attr.right.string
            && &a[range.clone()] == x
            && &b[range.clone()] == y
            && !hits.contains(range)
        {
            hits.push(range.clone())
        }
    }
    hits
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
