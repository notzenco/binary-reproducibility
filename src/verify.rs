//! Read-only comparison of two pairs. The caller controls both builds.
use crate::{Options, Report, SectionDiff, diff, layout::Layout, read_file};
use serde::Serialize;
use std::{io, ops::Range, path::Path};

const LIMIT: usize = 64;

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Identical,
    Resolved,
    StillDifferent,
    Regressed,
}

#[derive(Serialize)]
pub struct Verification {
    pub outcome: Outcome,
    pub cleared: Changes,
    pub persisted: Changes,
    pub changed: Changes,
    pub introduced: Changes,
    pub range_limit: usize,
    pub left_code: CodeCheck,
    pub right_code: CodeCheck,
}

#[derive(Default, Serialize)]
pub struct Changes {
    pub bytes: usize,
    pub range_count: usize,
    pub omitted_ranges: usize,
    pub ranges: Vec<Range<usize>>,
}

impl Changes {
    fn record(&mut self, span: Range<usize>) {
        self.bytes += span.len();
        self.range_count += 1;
        if self.ranges.len() < LIMIT {
            self.ranges.push(span);
        } else {
            self.omitted_ranges += 1;
        }
    }
}

#[derive(Serialize)]
pub struct CodeCheck {
    pub status: &'static str,
    pub sections_checked: usize,
    /// For each changed executable section, left is before and right is after.
    pub changes: Vec<SectionDiff>,
}

fn code_check(before: &[u8], after: &[u8], a: &Layout, b: &Layout) -> CodeCheck {
    let mut changes = diff::match_sections(before, after, a, b, true);
    let sections_checked = changes.len();
    changes.retain(|s| s.different_bytes != 0);
    let status = if sections_checked == 0 {
        "unavailable"
    } else if changes.is_empty() {
        "unchanged"
    } else {
        "changed"
    };
    CodeCheck {
        status,
        sections_checked,
        changes,
    }
}

/// Compare four snapshots. Rebuild A corresponds to original A, and likewise for B.
/// Repeated positions are compared without trying to align shifted data.
pub fn verify_bytes(before: [&[u8]; 2], after: [&[u8]; 2], options: Options) -> Report {
    let [a, b] = before.map(Layout::read);
    let [c, d] = after.map(Layout::read);
    let mut first = diff::compare_layouts(before[0], before[1], &a, &b, options);
    let mut last = diff::compare_layouts(after[0], after[1], &c, &d, options);
    first.id = "before";
    last.id = "after";
    let mut check = Verification {
        outcome: match (first.identical, last.identical) {
            (true, true) => Outcome::Identical,
            (false, true) => Outcome::Resolved,
            (false, false) => Outcome::StillDifferent,
            (true, false) => Outcome::Regressed,
        },
        cleared: Changes::default(),
        persisted: Changes::default(),
        changed: Changes::default(),
        introduced: Changes::default(),
        range_limit: LIMIT,
        left_code: code_check(before[0], after[0], &a, &c),
        right_code: code_check(before[1], after[1], &b, &d),
    };
    // The two pair reports retain a bounded set of ranges. Classify directly
    // from the snapshots so even a late, omitted mismatch can change the result.
    let len = before
        .into_iter()
        .chain(after)
        .map(<[u8]>::len)
        .max()
        .unwrap();
    let mut previous = None;
    let mut start = 0;
    for i in 0..=len {
        let old = (before[0].get(i), before[1].get(i));
        let new = (after[0].get(i), after[1].get(i));
        let current = match (old.0 != old.1, new.0 != new.1) {
            (false, false) => None,
            (true, false) => Some(Kind::Cleared),
            (false, true) => Some(Kind::Introduced),
            (true, true) if old == new => Some(Kind::Persisted),
            (true, true) => Some(Kind::Changed),
        };
        if current != previous {
            if let Some(kind) = previous {
                let group = match kind {
                    Kind::Cleared => &mut check.cleared,
                    Kind::Introduced => &mut check.introduced,
                    Kind::Persisted => &mut check.persisted,
                    Kind::Changed => &mut check.changed,
                };
                group.record(start..i);
            }
            previous = current;
            start = i;
        }
    }
    Report {
        tool_version: env!("CARGO_PKG_VERSION"),
        schema_version: 1,
        comparisons: vec![first, last],
        verification: Some(check),
        experiment: None,
    }
}

#[derive(PartialEq)]
enum Kind {
    Cleared,
    Persisted,
    Changed,
    Introduced,
}

/// Read each argument once. No build commands are invoked.
pub fn verify_files(before: [&Path; 2], after: [&Path; 2], options: Options) -> io::Result<Report> {
    let load = |label: &str, path: &Path| {
        read_file(path).map_err(|e| io::Error::new(e.kind(), format!("{label} input: {e}")))
    };
    let a = load("before left", before[0])?;
    let b = load("before right", before[1])?;
    let c = load("after left", after[0])?;
    let d = load("after right", after[1])?;
    let mut report = verify_bytes([&a, &b], [&c, &d], options);
    if options.paths {
        for (pair, paths) in report.comparisons.iter_mut().zip([before, after]) {
            pair.left.path = Some(paths[0].display().to_string());
            pair.right.path = Some(paths[1].display().to_string());
        }
    }
    Ok(report)
}
