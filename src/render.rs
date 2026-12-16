use crate::{Comparison, Report, Span};
use std::fmt::Write;
mod markdown;

impl Report {
    /// All file-derived text enters the page through JSON, never HTML markup.
    pub fn html(&self) -> serde_json::Result<String> {
        let json = serde_json::to_string(self)?
            .replace('&', r"\u0026")
            .replace('<', r"\u003c")
            .replace('>', r"\u003e");
        Ok(include_str!("report/index.html")
            .replacen("/*STYLE*/", include_str!("report/style.css"), 1)
            .replacen("/*EVIDENCE*/", include_str!("report/evidence.js"), 1)
            .replacen("/*ALIGNMENT*/", include_str!("report/alignment.js"), 1)
            .replacen(
                "/*INVESTIGATION*/",
                include_str!("report/investigation.js"),
                1,
            )
            .replacen("/*LAYOUT*/", include_str!("report/layout.js"), 1)
            .replacen("/*LINKER*/", include_str!("report/linker.js"), 1)
            .replacen("/*APP*/", include_str!("report/view.js"), 1)
            .replacen("<!--REPORT-->", &json, 1))
    }

    pub fn terminal(&self) -> String {
        let mut out = String::new();
        if let Some(check) = &self.verification {
            verification(&mut out, check);
        }
        for (index, pair) in self
            .comparisons
            .iter()
            .chain(self.experiment.iter().map(|e| &e.mapping_effect))
            .enumerate()
        {
            if index != 0 {
                out.push('\n');
            }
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
            if let Some(link) = &pair.linker {
                writeln!(out, "  Linker fields  {}", linker_summary(link)).unwrap();
                for field in std::iter::once(&link.identifier).chain(&link.signature) {
                    for note in &field.warnings {
                        writeln!(out, "    Partial analysis  {note}").unwrap();
                    }
                    let locate = |loc: &Option<crate::linker::Location>| {
                        loc.as_ref()
                            .map_or_else(|| "—".to_owned(), |l| bounds(Some(&l.span)))
                    };
                    writeln!(
                        out,
                        "    {}  A {}  B {}",
                        field.kind,
                        locate(&field.left),
                        locate(&field.right)
                    )
                    .unwrap();
                }
                if link.signature.is_some() {
                    writeln!(
                        out,
                        "    Signature payload comparison only. Validity was not checked."
                    )
                    .unwrap();
                }
            }
            evidence(&mut out, pair);
            if let Some(view) = &pair.attribution {
                writeln!(
                    out,
                    "  Layout at file offsets  {}",
                    layout_counts(&view.totals)
                )
                .unwrap();
                if let Some(row) = view
                    .sections
                    .iter()
                    .filter(|s| s.shift != 0)
                    .max_by_key(|s| s.counts.intact_move + s.counts.shifted_match)
                    && let Some(sample) = row.samples.iter().find(|s| {
                        matches!(
                            s.kind,
                            crate::attribution::Kind::IntactMove
                                | crate::attribution::Kind::ShiftedMatch
                        )
                    })
                {
                    let p = sample.offset as i64;
                    writeln!(
                        out,
                        "    {}  shift {:+} B  A[{p}] = B[{}]  B[{p}] = A[{}]",
                        row.name,
                        row.shift,
                        p + row.shift,
                        p - row.shift
                    )
                    .unwrap();
                }
            }
            if let Some(view) = &pair.alignment {
                writeln!(
                    out,
                    "  Alignment  {} edits, {} bytes matched, {} matched at shifted offsets",
                    view.edit_count, view.matched_bytes, view.shifted_bytes
                )
                .unwrap();
                if let Some(note) = view.warning {
                    writeln!(out, "    Partial  {note} Raw counts are complete.").unwrap();
                }
                let changes = view.segments.iter().filter(|s| s.kind != "equal");
                for seg in changes.clone().take(3) {
                    writeln!(
                        out,
                        "    {}  A {}  B {}",
                        seg.kind,
                        bounds(Some(&seg.left)),
                        bounds(Some(&seg.right))
                    )
                    .unwrap();
                }
                if changes.count() > 3 {
                    writeln!(out, "    Further aligned ranges in JSON and HTML.").unwrap();
                }
            }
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
        }
        if let Some(e) = &self.linked_experiment {
            writeln!(
                out,
                "\nEmbedded file!() paths   {} → mapped {}",
                bounds(e.original_path.as_ref()),
                bounds(e.mapped_path.as_ref())
            )
            .unwrap();
            writeln!(
                out,
                "Path differences   {} B   Unexplained outside linker fields   {} B",
                e.root_bytes, e.unexplained_bytes
            )
            .unwrap();
            writeln!(
                out,
                "{}  {}\nLink driver  {}",
                e.compiler.lines().next().unwrap_or_default(),
                e.target,
                e.driver
            )
            .unwrap();
            writeln!(
                out,
                "rustc {} {} -o meter <root>/linked.rs",
                e.flags.join(" "),
                e.original_mapping
            )
            .unwrap();
            writeln!(out, "Replace mapping with {}. {}", e.mapping, e.change).unwrap();
            writeln!(
                out,
                "Source SHA-256 {}\nEdited SHA-256 {}",
                e.source_sha256, e.changed_source_sha256
            )
            .unwrap();
        }
        if let Some(e) = &self.experiment {
            out.push('\n');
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
            let counts = &e.mapping_attribution;
            writeln!(
                out,
                "Before layout analysis   {} B in the replaced table   {} B in linked references   {} B remaining",
                counts.string_table_bytes, counts.reference_bytes, counts.unexplained_bytes
            ).unwrap();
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

fn field(loc: &crate::dwarf::Location) -> String {
    let mut label = bounds(Some(&loc.field));
    if let Some(addend) = &loc.relocation {
        write!(label, " via RELA addend {}", bounds(Some(addend))).unwrap();
    }
    label
}

fn evidence(out: &mut String, pair: &Comparison) {
    let Some(d) = &pair.dwarf else { return };
    for note in &d.warnings {
        writeln!(out, "  Partial analysis  {note}").unwrap();
    }
    if let Some(alt) = pair.finding.alternative {
        writeln!(out, "  Alternatives  {alt}").unwrap()
    }
    if let Some(action) = pair.finding.verification {
        writeln!(out, "  Verify  {action}").unwrap()
    }
    if pair.identical {
        return;
    }
    let changes = d.attributes.iter().filter(|a| a.changed);
    for a in changes.clone().take(3) {
        writeln!(
            out,
            "  Unit {}  {}   A {} → {}   B {} → {}",
            a.unit,
            a.name,
            field(&a.left),
            bounds(Some(&a.left.string)),
            field(&a.right),
            bounds(Some(&a.right.string))
        )
        .unwrap();
    }
    if changes.count() > 3 {
        writeln!(out, "  Further unit changes in JSON and HTML.").unwrap()
    }
    if let Some(delta) = d.table_delta {
        writeln!(
            out,
            "  {}  {delta:+} B   {} linked reference{}   {} section{} moved intact",
            if pair.left.format == "ELF 64" {
                ".debug_str"
            } else {
                "__debug_str"
            },
            d.linked_references,
            plural(d.linked_references),
            d.moved_unchanged,
            plural(d.moved_unchanged)
        )
        .unwrap();
    }
    for g in d.references.iter().filter(|g| g.shifted > 0) {
        writeln!(
            out,
            "  {}   {} shifted, {} linked, {} changed offset bytes",
            g.section, g.shifted, g.linked, g.shifted_bytes
        )
        .unwrap();
        if let Some(s) = g.samples.first() {
            writeln!(
                out,
                "    {}   A {} → {}   B {} → {}",
                s.name,
                field(&s.left),
                bounds(Some(&s.left.string)),
                field(&s.right),
                bounds(Some(&s.right.string))
            )
            .unwrap();
        }
    }
}

fn verification(out: &mut String, check: &crate::verify::Verification) {
    use crate::verify::Outcome;
    let title = match check.outcome {
        Outcome::Identical => "IDENTICAL  Both pairs match internally.",
        Outcome::Resolved => "RESOLVED  Rebuilt files match.",
        Outcome::StillDifferent => "STILL DIFFERENT  Rebuilt files differ.",
        Outcome::Regressed => "REGRESSED  Only the original pair matches.",
    };
    writeln!(out, "{title} Cause unverified.").unwrap();
    if let Some(gate) = check.code_gate {
        writeln!(out, "  Code gate: {}", gate.label()).unwrap();
    }
    for (label, group) in [
        ("cleared", &check.cleared),
        ("persisted", &check.persisted),
        ("changed but still different", &check.changed),
        ("introduced", &check.introduced),
    ] {
        write!(out, "  {} {label}", group.bytes).unwrap();
        for span in group.ranges.iter().take(3) {
            write!(out, "  [{}..{})", span.start, span.end).unwrap();
        }
        if group.range_count > 3 {
            write!(
                out,
                "  (3 of {} ranges, {} omitted in JSON and HTML)",
                group.range_count, group.omitted_ranges
            )
            .unwrap();
        }
        out.push('\n');
    }
    writeln!(
        out,
        "  Positions use equal file offsets. A shift can change these counts."
    )
    .unwrap();
    for (label, code) in [("A", &check.left_code), ("B", &check.right_code)] {
        writeln!(
            out,
            "  Code {label}: {} ({} section{} checked)",
            code.status,
            code.sections_checked,
            plural(code.sections_checked)
        )
        .unwrap();
        for section in code.changes.iter().take(4) {
            writeln!(
                out,
                "    {}  {}  before {}  after {}",
                section.name,
                section.status,
                bounds(section.left.as_ref()),
                bounds(section.right.as_ref())
            )
            .unwrap();
        }
        if code.changes.len() > 4 {
            writeln!(out, "    Further changes in JSON and HTML.").unwrap();
        }
    }
    out.push('\n');
}

fn layout_counts(c: &crate::attribution::Counts) -> String {
    [
        (c.string_table, "string table"),
        (c.reference, "linked reference"),
        (c.intact_move, "intact move"),
        (c.shifted_match, "shifted match"),
        (c.moved_reference, "moved reference"),
        (c.content, "other content"),
        (c.unresolved, "unresolved"),
    ]
    .into_iter()
    .filter(|(count, _)| *count != 0)
    .map(|(count, label)| format!("{count} {label}"))
    .collect::<Vec<_>>()
    .join(" · ")
}

fn linker_summary(link: &crate::linker::Analysis) -> String {
    let parts = std::iter::once(&link.identifier)
        .chain(&link.signature)
        .map(|f| {
            format!(
                "{} {} ({} at matching offsets)",
                f.kind,
                f.status.replace('_', " "),
                f.at_offsets
            )
        })
        .collect::<Vec<_>>();
    format!(
        "{} · {} other position{} · code {}",
        parts.join(" · "),
        link.other_bytes,
        plural(link.other_bytes),
        link.code_status
    )
}
