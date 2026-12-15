use crate::{Report, Span};
use std::fmt::Write;

impl Report {
    /// All file-derived text enters the page through JSON, never HTML markup.
    pub fn html(&self) -> serde_json::Result<String> {
        let json = serde_json::to_string(self)?
            .replace('&', r"\u0026")
            .replace('<', r"\u003c")
            .replace('>', r"\u003e");
        Ok(include_str!("report/index.html")
            .replacen("/*STYLE*/", include_str!("report/style.css"), 1)
            .replacen("/*APP*/", include_str!("report/view.js"), 1)
            .replacen("<!--REPORT-->", &json, 1))
    }

    pub fn terminal(&self) -> String {
        let mut out = String::new();
        for pair in &self.comparisons {
            let verdict = if pair.identical {
                "IDENTICAL"
            } else {
                "DIFFERENT"
            };
            writeln!(
                out,
                "{}  {verdict}  {} differing byte{} in {} range{}",
                pair.id,
                pair.different_bytes,
                plural(pair.different_bytes),
                pair.range_count,
                plural(pair.range_count)
            )
            .unwrap();
            if let Some(r) = pair
                .ranges
                .iter()
                .rev()
                .max_by_key(|r| r.extent().end - r.extent().start)
            {
                let s = r.extent();
                writeln!(out, "  Largest  {}  [{}..{})", s.region, s.start, s.end).unwrap();
            }
            writeln!(
                out,
                "  {}  {}",
                pair.finding.status, pair.finding.explanation
            )
            .unwrap();
            for (side, file) in [("A", &pair.left), ("B", &pair.right)] {
                writeln!(
                    out,
                    "  {side}  {} B  {}  SHA-256 {}",
                    file.size, file.format, file.sha256
                )
                .unwrap();
                if let Some(path) = &file.path {
                    writeln!(out, "     {path:?}").unwrap();
                }
                if let Some(note) = file.warning {
                    writeln!(out, "     {note}").unwrap();
                }
            }
            for section in pair.sections.iter().filter(|s| s.status != "unchanged") {
                writeln!(
                    out,
                    "  {}  {}  A {}  B {}  {} differing section byte{}",
                    section.name,
                    section.status,
                    bounds(section.left.as_ref()),
                    bounds(section.right.as_ref()),
                    section.different_bytes,
                    plural(section.different_bytes)
                )
                .unwrap();
            }
            for range in pair.ranges.iter().take(8) {
                writeln!(
                    out,
                    "  A {}  |  B {}",
                    span(range.left.as_ref()),
                    span(range.right.as_ref())
                )
                .unwrap();
            }
            if pair.range_count > 8 {
                writeln!(
                    out,
                    "  Showing 8 of {}. JSON and HTML retain {} ranges ({} omitted).",
                    pair.range_count,
                    pair.ranges.len(),
                    pair.omitted_ranges
                )
                .unwrap();
            }
            out.push('\n');
        }
        if let Some(e) = &self.experiment {
            let intervals = |hits: &[std::ops::Range<usize>]| {
                hits.iter()
                    .map(|r| bounds(Some(r)))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            writeln!(
                out,
                "Root strings   {} → mapped {}",
                intervals(&e.root_matches),
                intervals(&e.mapped_matches)
            )
            .unwrap();
            writeln!(
                out,
                "Differences inside root strings   {} B     Unexplained   {} B",
                e.root_bytes, e.unexplained_bytes
            )
            .unwrap();
            writeln!(
                out,
                "{}  {}",
                e.compiler.lines().next().unwrap_or_default(),
                e.target
            )
            .unwrap();
            writeln!(out, "rustc {} -o meter.o fixture.rs", e.flags.join(" ")).unwrap();
            writeln!(out, "Rebuild adds {}. {}", e.mapping, e.change).unwrap();
            writeln!(
                out,
                "Source SHA-256 {}\nEdited SHA-256 {}",
                e.source_sha256, e.changed_source_sha256
            )
            .unwrap();
        }
        out
    }
}

fn bounds(range: Option<&std::ops::Range<usize>>) -> String {
    range.map_or_else(|| "absent".into(), |r| format!("[{}..{})", r.start, r.end))
}

fn span(side: Option<&Span>) -> String {
    side.map_or_else(
        || "EOF".into(),
        |s| {
            let mut label = format!("[{}..{}) {}", s.start, s.end, s.region);
            if let Some(hex) = &s.preview {
                write!(label, "  {hex}").unwrap();
            }
            label
        },
    )
}

fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}
