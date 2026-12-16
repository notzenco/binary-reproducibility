//! CI summaries include counters and tool-defined labels only. File names,
//! section names and decoded data can contain arbitrary Markdown.
use crate::{Comparison, Report};
use std::fmt::Write;

impl Report {
    /// A compact job summary, independent of path and preview options.
    pub fn markdown(&self) -> String {
        let mut out = String::from("## bytewhy");
        if let Some(check) = &self.verification {
            let outcome = match check.outcome {
                crate::verify::Outcome::Identical => "Both pairs match",
                crate::verify::Outcome::Resolved => "Rebuilt files match",
                crate::verify::Outcome::Regressed => "New differences after rebuild",
                crate::verify::Outcome::StillDifferent => "Rebuilt files still differ",
            };
            writeln!(out, " · {outcome}\n").unwrap();
            if let Some(gate) = check.code_gate {
                writeln!(
                    out,
                    "Code gate **{}**. Both code checks must be unchanged.\n",
                    gate.label()
                )
                .unwrap();
            }
            writeln!(
                out,
                "Executable sections · A **{}** · B **{}**. Cause unverified.\n",
                check.left_code.status, check.right_code.status
            )
            .unwrap();
            writeln!(out, "| Cleared | Persisted | Changed | Introduced |\n|---:|---:|---:|---:|\n| {} | {} | {} | {} |\n",check.cleared.bytes,check.persisted.bytes,check.changed.bytes,check.introduced.bytes).unwrap();
        } else {
            out.push_str(
                if self.experiment.is_some() || self.linked_experiment.is_some() {
                    " · Controlled rebuild\n\n"
                } else {
                    " · Binary comparison\n\n"
                },
            );
        }
        out.push_str("| Pair | Verdict | Differing positions | Ranges | Largest interval |\n|---|---|---:|---:|---|\n");
        for pair in &self.comparisons {
            let label = match pair.id {
                "before" => "Before",
                "after" => "After",
                "original" => "Original",
                "mapped" => "Mapped",
                "control" => "Control",
                _ => "A / B",
            };
            let verdict = if pair.identical {
                "Identical"
            } else {
                "Different"
            };
            let largest = pair
                .ranges
                .iter()
                .rev()
                .map(|r| r.extent())
                .max_by_key(|s| s.end - s.start)
                .map_or_else(|| "—".into(), |s| format!("`[{}, {})`", s.start, s.end));
            writeln!(
                out,
                "| {label} | {verdict} | {} | {} | {largest} |",
                pair.different_bytes, pair.range_count
            )
            .unwrap();
        }
        for pair in &self.comparisons {
            notes(&mut out, pair);
        }
        writeln!(
            out,
            "\n_Zero-based, end-exclusive file offsets · bytewhy {}_",
            env!("CARGO_PKG_VERSION")
        )
        .unwrap();
        out
    }
}

fn notes(out: &mut String, pair: &Comparison) {
    let label = match pair.id {
        "before" => "Before",
        "after" => "After",
        "original" => "Original",
        "mapped" => "Mapped",
        "control" => "Control",
        _ => "Comparison",
    };
    if let Some(link) = &pair.linker {
        writeln!(
            out,
            "\n- {label} · Linker fields · {}",
            super::linker_summary(link)
        )
        .unwrap();
        if !link.identifier.warnings.is_empty()
            || link
                .signature
                .as_ref()
                .is_some_and(|f| !f.warnings.is_empty())
        {
            writeln!(
                out,
                "\n- {label} · Partial linker analysis. Raw counts are complete."
            )
            .unwrap();
        }
    }
    if let Some(view) = &pair.attribution {
        writeln!(
            out,
            "\n- {label} · Layout at file offsets · {}",
            super::layout_counts(&view.totals)
        )
        .unwrap();
    }
    if let Some(name) = pair.finding.subject {
        writeln!(
            out,
            "\n- {label} · Hypothesis · `{name}` changed. Check the build inputs."
        )
        .unwrap();
    }
    if pair.omitted_ranges > 0 {
        writeln!(
            out,
            "\n- {label} · {} omitted ranges in detailed reports. Totals include every position.",
            pair.omitted_ranges
        )
        .unwrap();
    }
    if pair.left.warning.is_some()
        || pair.right.warning.is_some()
        || pair.dwarf.as_ref().is_some_and(|d| !d.warnings.is_empty())
    {
        writeln!(
            out,
            "\n- {label} · Partial format analysis. Raw counts are complete."
        )
        .unwrap();
    }
    if pair.alignment.as_ref().is_some_and(|a| !a.complete) {
        writeln!(
            out,
            "\n- {label} · Partial alignment. Inspect unresolved spans in the HTML report."
        )
        .unwrap();
    }
}
