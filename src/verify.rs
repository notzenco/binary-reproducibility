//! Read-only comparison of two pairs. The caller controls both builds.
use crate::{
    Options, Report, SectionDiff, diff,
    input::{self, Input},
};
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code_gate: Option<CodeGate>,
}

#[derive(Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CodeGate {
    Passed,
    Changed,
    Unavailable,
}

impl CodeGate {
    pub fn label(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Changed => "changed",
            Self::Unavailable => "unavailable",
        }
    }
}

impl Verification {
    /// Require positive evidence on both sides, independently of pair identity.
    pub fn require_unchanged_code(&mut self) -> CodeGate {
        let gate = match (self.left_code.status, self.right_code.status) {
            ("unchanged", "unchanged") => CodeGate::Passed,
            ("changed", _) | (_, "changed") => CodeGate::Changed,
            _ => CodeGate::Unavailable,
        };
        self.code_gate = Some(gate);
        gate
    }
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

fn code_check(before: &Input, after: &Input) -> io::Result<CodeCheck> {
    let mut changes = diff::match_sections(before, after, true)?;
    let sections_checked = changes.len();
    changes.retain(|s| s.different_bytes != 0);
    let status = if sections_checked == 0 {
        "unavailable"
    } else if changes.is_empty() {
        "unchanged"
    } else {
        "changed"
    };
    Ok(CodeCheck {
        status,
        sections_checked,
        changes,
    })
}

/// Compare four snapshots. Rebuild A corresponds to original A, and likewise for B.
/// Repeated positions are compared without trying to align shifted data.
pub fn verify_bytes(before: [&[u8]; 2], after: [&[u8]; 2], options: Options) -> Report {
    verify(before.map(Input::memory), after.map(Input::memory), options)
        .expect("slice verification requires no file I/O")
}

fn verify([a, b]: [Input; 2], [c, d]: [Input; 2], options: Options) -> io::Result<Report> {
    let mut old = diff::Raw::default();
    let mut new = diff::Raw::default();
    let mut history = History::default();
    let [ha, hb, hc, hd] = input::scan([&a, &b, &c, &d], |start, [x, y, u, v]| {
        old.feed([&a, &b], start, x, y);
        new.feed([&c, &d], start, u, v);
        history.feed(start, x, y, u, v);
    })?;
    history.transition(
        None,
        [&a, &b, &c, &d].iter().map(|i| i.data.len()).max().unwrap(),
    );
    let left_code = code_check(&a, &c)?;
    let right_code = code_check(&b, &d)?;
    let mut first = old.finish(&a, &b, [ha, hb], options)?;
    let mut last = new.finish(&c, &d, [hc, hd], options)?;
    first.id = "before";
    last.id = "after";
    let check = Verification {
        outcome: match (first.identical, last.identical) {
            (true, true) => Outcome::Identical,
            (false, true) => Outcome::Resolved,
            (false, false) => Outcome::StillDifferent,
            (true, false) => Outcome::Regressed,
        },
        cleared: history.cleared,
        persisted: history.persisted,
        changed: history.changed,
        introduced: history.introduced,
        range_limit: LIMIT,
        left_code,
        right_code,
        code_gate: None,
    };
    Ok(Report {
        tool_version: env!("CARGO_PKG_VERSION"),
        schema_version: 1,
        comparisons: vec![first, last],
        verification: Some(check),
        experiment: None,
        linked_experiment: None,
    })
}

#[derive(PartialEq)]
enum Kind {
    Cleared,
    Persisted,
    Changed,
    Introduced,
}

#[derive(Default)]
struct History {
    cleared: Changes,
    persisted: Changes,
    changed: Changes,
    introduced: Changes,
    active: Option<Kind>,
    start: usize,
}

impl History {
    fn transition(&mut self, to: Option<Kind>, pos: usize) {
        if self.active == to {
            return;
        }
        if let Some(kind) = &self.active {
            let group = match kind {
                Kind::Cleared => &mut self.cleared,
                Kind::Persisted => &mut self.persisted,
                Kind::Changed => &mut self.changed,
                Kind::Introduced => &mut self.introduced,
            };
            group.record(self.start..pos);
        }
        self.active = to;
        self.start = pos;
    }

    fn feed(&mut self, base: usize, a: &[u8], b: &[u8], c: &[u8], d: &[u8]) {
        if a == b && c == d {
            self.transition(None, base);
            return;
        }
        let len = a.len().max(b.len()).max(c.len()).max(d.len());
        for i in 0..len {
            let old = (a.get(i), b.get(i));
            let new = (c.get(i), d.get(i));
            let kind = match (old.0 != old.1, new.0 != new.1) {
                (false, false) => None,
                (true, false) => Some(Kind::Cleared),
                (false, true) => Some(Kind::Introduced),
                (true, true) if old == new => Some(Kind::Persisted),
                (true, true) => Some(Kind::Changed),
            };
            self.transition(kind, base + i);
        }
    }
}

/// Verify four files within the default size guard.
pub fn verify_files(before: [&Path; 2], after: [&Path; 2], options: Options) -> io::Result<Report> {
    verify_paths(before, after, options, false)
}

/// Verify four large files with bounded buffers and the same exit semantics.
pub fn verify_files_streaming(
    before: [&Path; 2],
    after: [&Path; 2],
    options: Options,
) -> io::Result<Report> {
    verify_paths(before, after, options, true)
}

fn verify_paths(
    before: [&Path; 2],
    after: [&Path; 2],
    options: Options,
    stream: bool,
) -> io::Result<Report> {
    verify(
        [
            Input::open(before[0], "before left", options, stream)?,
            Input::open(before[1], "before right", options, stream)?,
        ],
        [
            Input::open(after[0], "after left", options, stream)?,
            Input::open(after[1], "after right", options, stream)?,
        ],
        options,
    )
}
