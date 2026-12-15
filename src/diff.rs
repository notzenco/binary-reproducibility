//! Raw differences are always positional. Section matches are a separate view.
use super::{Comparison, Difference, Edit, FileInfo, Finding, Options, SectionDiff, Span, digest};
use crate::layout::Layout;
use std::{collections::BTreeMap, ops::Range};

pub const RANGE_LIMIT: usize = 256;
pub const PREVIEW_LIMIT: usize = 16;

pub fn compare(a: &[u8], b: &[u8], options: Options) -> Comparison {
    let left = Layout::read(a);
    let right = Layout::read(b);
    compare_layouts(a, b, &left, &right, options)
}

pub(crate) fn compare_layouts(
    a: &[u8],
    b: &[u8],
    left: &Layout,
    right: &Layout,
    options: Options,
) -> Comparison {
    let sections = match_sections(a, b, left, right, false);
    let mut raw = Raw::default();

    // Never let a run cross a boundary on either side, even at EOF.
    let mut pos = 0;
    while pos < a.len().max(b.len()) {
        let l = left.at(pos);
        let r = right.at(pos);
        let end = l
            .map_or(usize::MAX, |s| s.span.end)
            .min(r.map_or(usize::MAX, |s| s.span.end));
        if l.is_none() || r.is_none() {
            raw.push(pos..end);
        } else if a[pos..end] != b[pos..end] {
            while pos < end {
                while pos < end && a[pos] == b[pos] {
                    pos += 1
                }
                let start = pos;
                while pos < end && a[pos] != b[pos] {
                    pos += 1
                }
                if start < pos {
                    raw.push(start..pos);
                }
            }
        }
        pos = end;
    }

    let ranges = raw
        .kept
        .iter()
        .map(|run| Difference {
            left: span(a, left, run, options.bytes),
            right: span(b, right, run, options.bytes),
        })
        .collect::<Vec<_>>();
    let identical = raw.bytes == 0;
    let single_edit = single_edit(a, b);
    let dwarf = crate::dwarf::analyze(a, b, left, right, &sections);
    let finding = if identical {
        Finding::new(
            "observation",
            "Every byte matches in this pair. Other environments were not tested.",
        )
    } else if let Some(finding) = dwarf.as_ref().and_then(crate::dwarf::Analysis::hypothesis) {
        finding
    } else if let Some(edit) = &single_edit {
        Finding::new(
            "observation",
            format!(
                "A single {} (length {}, offset {}) aligns the files. The common prefix and suffix match. Cause unknown.",
                edit.kind, edit.length, edit.offset
            ),
        )
    } else if !sections.is_empty()
        && ranges.iter().all(|r| {
            r.left
                .as_ref()
                .is_some_and(|s| s.region.starts_with("__DWARF,"))
                && r.right
                    .as_ref()
                    .is_some_and(|s| s.region.starts_with("__DWARF,"))
        })
        && raw.count == ranges.len()
    {
        Finding::new(
            "hypothesis",
            "Only debug sections differ at these offsets. Check source paths and debug flags with a controlled rebuild.",
        )
    } else {
        Finding::new(
            "unexplained",
            "No controlled rebuild was supplied. Offsets alone cannot identify a cause.",
        )
    };
    Comparison {
        id: "pair",
        identical,
        left: info(a, left),
        right: info(b, right),
        different_bytes: raw.bytes,
        range_count: raw.count,
        range_limit: RANGE_LIMIT,
        hex_byte_limit: PREVIEW_LIMIT,
        omitted_ranges: raw.count - ranges.len(),
        ranges,
        sections,
        single_edit,
        finding,
        dwarf,
    }
}

#[derive(Default)]
struct Raw {
    kept: Vec<Range<usize>>,
    count: usize,
    bytes: usize,
    largest: usize,
}

impl Raw {
    fn push(&mut self, run: Range<usize>) {
        self.count += 1;
        self.bytes += run.len();
        let new_largest = run.len() > self.largest;
        self.largest = self.largest.max(run.len());
        if self.kept.len() < RANGE_LIMIT {
            self.kept.push(run);
        } else if new_largest {
            self.kept[RANGE_LIMIT - 1] = run;
        }
    }
}

fn info(data: &[u8], layout: &Layout) -> FileInfo {
    FileInfo {
        size: data.len(),
        sha256: digest(data),
        format: if layout.warning.is_some() {
            "raw"
        } else {
            "Mach-O 64"
        },
        warning: layout.warning,
        path: None,
    }
}

fn span(data: &[u8], layout: &Layout, run: &Range<usize>, preview: bool) -> Option<Span> {
    let region = layout.at(run.start)?.name.clone();
    Some(Span {
        start: run.start,
        end: run.end,
        region,
        preview: preview.then(|| {
            data[run.start..run.end.min(run.start + PREVIEW_LIMIT)]
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<Vec<_>>()
                .join(" ")
        }),
    })
}

fn single_edit(a: &[u8], b: &[u8]) -> Option<Edit> {
    if a.len() == b.len() {
        return None;
    }
    let (small, big, kind) = if a.len() < b.len() {
        (a, b, "insertion")
    } else {
        (b, a, "deletion")
    };
    let offset = small
        .iter()
        .zip(big)
        .position(|(x, y)| x != y)
        .unwrap_or(small.len());
    let length = big.len() - small.len();
    (small[offset..] == big[offset + length..]).then_some(Edit {
        kind,
        offset,
        length,
    })
}

pub(crate) fn match_sections(
    a: &[u8],
    b: &[u8],
    left: &Layout,
    right: &Layout,
    code_only: bool,
) -> Vec<SectionDiff> {
    if left.warning.is_some() || right.warning.is_some() {
        return vec![];
    }
    let mut pairs = BTreeMap::new();
    for region in left.sections().filter(|s| !code_only || s.executable) {
        pairs.entry(&region.name).or_insert((None, None)).0 = Some(region.span.clone());
    }
    for region in right.sections().filter(|s| !code_only || s.executable) {
        pairs.entry(&region.name).or_insert((None, None)).1 = Some(region.span.clone());
    }
    let mut results = Vec::new();
    for (name, (left, right)) in pairs {
        let x = left.as_ref().map_or(&[][..], |s| &a[s.clone()]);
        let y = right.as_ref().map_or(&[][..], |s| &b[s.clone()]);
        let mut different_bytes = x.len().abs_diff(y.len());
        let mut first_change = None;
        if x != y {
            for (pos, (v, w)) in x.iter().zip(y).enumerate() {
                if v != w {
                    different_bytes += 1;
                    first_change.get_or_insert(pos);
                }
            }
            first_change.get_or_insert(x.len().min(y.len()));
        }
        let status = match (&left, &right) {
            (None, _) => "added",
            (_, None) => "removed",
            (Some(l), Some(r)) => match (l.start != r.start, different_bytes > 0) {
                (true, true) => "moved_and_changed",
                (true, false) => "moved",
                (false, true) => "changed",
                (false, false) => "unchanged",
            },
        };
        results.push(SectionDiff {
            name: name.clone(),
            left,
            right,
            status,
            different_bytes,
            first_change,
        })
    }
    results.sort_by_key(|s| {
        (
            std::cmp::Reverse(s.different_bytes),
            s.status == "unchanged",
        )
    });
    results
}
