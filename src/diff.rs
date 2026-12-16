//! Raw differences are always positional. Section matches are a separate view.
use super::{Comparison, Difference, FileInfo, Finding, Options, SectionDiff, Span};
use crate::input::{self, BLOCK, Input};
use std::{collections::BTreeMap, io, ops::Range};

pub const RANGE_LIMIT: usize = 256;
pub const PREVIEW_LIMIT: usize = 16;

pub fn compare(a: &Input, b: &Input, options: Options) -> io::Result<Comparison> {
    let mut raw = Raw::default();
    let hashes = input::scan([a, b], |base, [x, y]| raw.feed([a, b], base, x, y))?;
    raw.finish(a, b, hashes, options)
}

#[derive(Default)]
pub(crate) struct Raw {
    pending: Option<usize>,
    outside: crate::attribution::Outside,
    last_end: usize,
    kept: Vec<Range<usize>>,
    count: usize,
    bytes: usize,
    largest: usize,
}

impl Raw {
    fn push(&mut self, run: Range<usize>) {
        self.last_end = run.end;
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

    // Count the open part exactly once, even when a run crosses read boundaries.
    fn through(&self, end: usize) -> usize {
        self.bytes + self.pending.map_or(0, |start| end - start)
    }

    pub(crate) fn feed(&mut self, [a, b]: [&Input; 2], base: usize, x: &[u8], y: &[u8]) {
        if x == y {
            if let Some(start) = self.pending.take() {
                self.push(start..base);
            }
            return;
        }
        let mut pos = base;
        let stop = base + x.len().max(y.len());
        while pos < stop {
            let l = a.layout.at(pos);
            let r = b.layout.at(pos);
            let boundary = l
                .map_or(usize::MAX, |s| s.span.end)
                .min(r.map_or(usize::MAX, |s| s.span.end));
            let end = boundary.min(stop);
            let before = self.through(pos);
            if l.is_none() || r.is_none() {
                self.pending.get_or_insert(pos);
            } else {
                let sub = pos - base..end - base;
                let (u, v) = (&x[sub.clone()], &y[sub]);
                if u != v || self.pending.is_some() {
                    for (i, (&a, &b)) in u.iter().zip(v).enumerate() {
                        if a == b {
                            if let Some(start) = self.pending.take() {
                                self.push(start..pos + i);
                            }
                        } else {
                            self.pending.get_or_insert(pos + i);
                        }
                    }
                }
            }
            // A region boundary closes the run. A read boundary leaves it open.
            if end == boundary
                && let Some(start) = self.pending.take()
            {
                self.push(start..end);
            }
            self.outside.record(l, r, self.through(end) - before);
            pos = end;
        }
    }

    pub(crate) fn finish(
        self,
        a: &Input,
        b: &Input,
        [left_hash, right_hash]: [String; 2],
        options: Options,
    ) -> io::Result<Comparison> {
        debug_assert!(self.pending.is_none());
        let last_end = self.last_end;
        let raw = self;
        let sections = match_sections(a, b, false)?;
        let ranges = raw
            .kept
            .iter()
            .map(|run| {
                Ok(Difference {
                    left: span(a, run, options.bytes)?,
                    right: span(b, run, options.bytes)?,
                })
            })
            .collect::<io::Result<Vec<_>>>()?;
        let identical = raw.bytes == 0;
        let (single_edit, alignment) = if let Some(first) = raw.kept.first() {
            crate::alignment::analyze(&a.data, &b.data, first.start, last_end)?
        } else {
            (None, None)
        };
        let mut dwarf = crate::dwarf::analyze(&a.data, &b.data, &a.layout, &b.layout, &sections);
        let attribution =
            crate::attribution::analyze(a, b, &sections, raw.bytes, raw.outside, dwarf.as_mut())?;
        let linker = crate::linker::analyze(a, b, &sections, raw.bytes)?;
        let finding = if identical {
            Finding::new(
                "observation",
                "Every byte matches in this pair. Other environments were not tested.",
            )
        } else if let Some(finding) = dwarf.as_ref().and_then(|d| d.hypothesis(a.layout.format)) {
            finding
        } else if let Some(finding) = linker.as_ref().and_then(|l| l.finding(raw.bytes)) {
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
                r.left.as_ref().is_some_and(|s| {
                    s.region.starts_with("__DWARF,") || s.region.starts_with(".debug_")
                }) && r.right.as_ref().is_some_and(|s| {
                    s.region.starts_with("__DWARF,") || s.region.starts_with(".debug_")
                })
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

        a.data.check()?;
        b.data.check()?;
        Ok(Comparison {
            id: "pair",
            identical,
            left: info(a, left_hash),
            right: info(b, right_hash),
            different_bytes: raw.bytes,
            range_count: raw.count,
            range_limit: RANGE_LIMIT,
            hex_byte_limit: PREVIEW_LIMIT,
            omitted_ranges: raw.count - ranges.len(),
            ranges,
            sections,
            single_edit,
            alignment,
            attribution,
            linker,
            finding,
            dwarf,
        })
    }
}

fn info(input: &Input, sha256: String) -> FileInfo {
    FileInfo {
        size: input.data.len(),
        sha256,
        format: input.layout.format,
        warning: if input.data.limited() {
            Some(input::PARTIAL)
        } else {
            input.layout.warning
        },
        path: input.path.clone(),
    }
}

fn span(input: &Input, run: &Range<usize>, preview: bool) -> io::Result<Option<Span>> {
    let Some(region) = input.layout.at(run.start) else {
        return Ok(None);
    };
    let preview = if preview {
        let mut buf = Vec::new();
        let bytes = input
            .data
            .read(run.start..run.end.min(run.start + PREVIEW_LIMIT), &mut buf)?;
        Some(
            bytes
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<Vec<_>>()
                .join(" "),
        )
    } else {
        None
    };
    Ok(Some(Span {
        start: run.start,
        end: run.end,
        region: region.name.clone(),
        preview,
    }))
}

fn section_kind(name: &str, executable: bool) -> &'static str {
    if executable {
        "code"
    } else if name.starts_with("__DWARF,")
        || [".debug_", ".zdebug_", ".rel.debug_", ".rela.debug_"]
            .iter()
            .any(|prefix| name.starts_with(prefix))
    {
        "debug"
    } else if name.starts_with("__LINKEDIT,")
        || name.starts_with(".note")
        || name.starts_with(".rel.")
        || name.starts_with(".rela.")
        || matches!(
            name,
            ".comment" | ".shstrtab" | ".strtab" | ".symtab" | ".dynstr" | ".dynsym" | ".dynamic"
        )
    {
        "metadata"
    } else {
        "other"
    }
}

pub(crate) fn match_sections(
    a: &Input,
    b: &Input,
    code_only: bool,
) -> io::Result<Vec<SectionDiff>> {
    let (left, right) = (&a.layout, &b.layout);
    if left.warning.is_some() || right.warning.is_some() || left.format != right.format {
        return Ok(vec![]);
    }
    let mut pairs = BTreeMap::new();
    for region in left.sections().filter(|s| !code_only || s.executable) {
        pairs.entry(&region.name).or_insert((None, None)).0 = Some(region);
    }
    for region in right.sections().filter(|s| !code_only || s.executable) {
        pairs.entry(&region.name).or_insert((None, None)).1 = Some(region);
    }
    let mut results = Vec::new();
    let (mut xbuf, mut ybuf) = (Vec::new(), Vec::new());
    for (name, (left, right)) in pairs {
        let executable = left.is_some_and(|s| s.executable) || right.is_some_and(|s| s.executable);
        let left = left.map(|s| s.span.clone());
        let right = right.map(|s| s.span.clone());
        let x = left.clone().unwrap_or(0..0);
        let y = right.clone().unwrap_or(0..0);
        let mut different_bytes = x.len().abs_diff(y.len());
        let mut first_change = None;
        let len = x.len().min(y.len());
        for offset in (0..len).step_by(BLOCK) {
            let end = len.min(offset + BLOCK);
            let l = a.data.read(x.start + offset..x.start + end, &mut xbuf)?;
            let r = b.data.read(y.start + offset..y.start + end, &mut ybuf)?;
            if l != r {
                for (i, (u, v)) in l.iter().zip(r).enumerate() {
                    if u != v {
                        different_bytes += 1;
                        first_change.get_or_insert(offset + i);
                    }
                }
            }
        }
        if x.len() != y.len() {
            first_change.get_or_insert(len);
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
            kind: section_kind(name, executable),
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
    Ok(results)
}
