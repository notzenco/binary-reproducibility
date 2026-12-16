//! Account for a mismatch only inside the intersection of the two physical
//! ranges of a matched section. A position belongs to at most one such pair.
use crate::{
    SectionDiff,
    input::{BLOCK, Input},
    layout::Region,
};
use serde::Serialize;
use std::{io, ops::Range};

#[derive(Serialize)]
pub struct Attribution {
    pub totals: Counts,
    /// Subset of unresolved positions outside all same-section intersections.
    pub outside_overlap: usize,
    pub sections: Vec<SectionImpact>,
}

#[derive(Serialize)]
pub struct SectionImpact {
    pub name: String,
    /// Signed changes from A to B, in bytes.
    pub shift: i64,
    pub size_change: i64,
    pub follows: Option<String>,
    pub gap_change: Option<i64>,
    pub overlap: Option<Range<usize>>,
    pub counts: Counts,
    /// First file offset in each nonempty category, even when raw ranges were omitted.
    pub samples: Vec<Sample>,
}

#[derive(Serialize)]
pub struct Sample {
    pub kind: Kind,
    pub offset: usize,
}

#[derive(Serialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    IntactMove,
    ShiftedMatch,
    Content,
    Unresolved,
}

#[derive(Default, Serialize)]
pub struct Counts {
    pub intact_move: usize,
    pub shifted_match: usize,
    pub moved_reference: usize,
    pub content: usize,
    pub unresolved: usize,
}

impl Counts {
    fn bucket(&mut self, kind: Kind) -> &mut usize {
        match kind {
            Kind::IntactMove => &mut self.intact_move,
            Kind::ShiftedMatch => &mut self.shifted_match,
            Kind::Content => &mut self.content,
            Kind::Unresolved => &mut self.unresolved,
        }
    }
}

impl SectionImpact {
    fn record(&mut self, kind: Kind, offset: usize, count: usize) {
        let total = self.counts.bucket(kind);
        if *total == 0 {
            self.samples.push(Sample { kind, offset });
        }
        *total += count;
    }
}

fn previous<'a>(input: &'a Input, start: usize) -> Option<&'a Region> {
    let regions = &input.layout.regions;
    let i = regions.partition_point(|r| r.span.start < start);
    regions[..i].iter().rev().find(|r| r.section)
}

fn gap(a: &Input, b: &Input, x: usize, y: usize) -> (Option<String>, Option<i64>) {
    if let (Some(l), Some(r)) = (previous(a, x), previous(b, y))
        && l.name == r.name
    {
        let delta = (y - r.span.end) as i64 - (x - l.span.end) as i64;
        (Some(l.name.clone()), Some(delta))
    } else {
        (None, None)
    }
}

pub(crate) fn analyze(
    a: &Input,
    b: &Input,
    sections: &[SectionDiff],
    different: usize,
) -> io::Result<Option<Attribution>> {
    if sections.is_empty() || different == 0 {
        return Ok(None);
    }
    let mut ordered: Vec<_> = sections
        .iter()
        .filter_map(|s| Some((s, s.left.as_ref()?, s.right.as_ref()?)))
        .collect();
    ordered.sort_by_key(|(_, x, _)| x.start);
    let mut result = Attribution {
        totals: Counts::default(),
        outside_overlap: different,
        sections: Vec::new(),
    };
    let mut buffers = [const { Vec::new() }; 4];
    for (section, x, y) in ordered {
        if section.status == "unchanged" {
            continue;
        }
        let overlap = x.start.max(y.start)..x.end.min(y.end);
        let (follows, gap_change) = gap(a, b, x.start, y.start);
        let mut row = SectionImpact {
            name: section.name.clone(),
            shift: y.start as i64 - x.start as i64,
            size_change: y.len() as i64 - x.len() as i64,
            follows,
            gap_change,
            overlap: (!overlap.is_empty()).then_some(overlap.clone()),
            counts: Counts::default(),
            samples: Vec::new(),
        };
        if row.shift == 0 {
            // At equal starts the scan already knows this count. Length-only
            // differences fall outside the overlap and can touch unrelated data.
            let count = section.different_bytes - x.len().abs_diff(y.len());
            if count > 0 {
                row.record(
                    Kind::Content,
                    x.start + section.first_change.unwrap(),
                    count,
                );
            }
        } else if !overlap.is_empty() {
            let [u, v, from_a, from_b] = &mut buffers;
            let intact = section.different_bytes == 0;
            for start in (overlap.start..overlap.end).step_by(BLOCK) {
                let end = start + BLOCK.min(overlap.end - start);
                let left = a.data.read(start..end, u)?;
                let right = b.data.read(start..end, v)?;
                if left == right {
                    continue;
                }
                // For p in the overlap, B[p] maps back to A[p-shift] and
                // A[p] maps to B[p+shift]. Resizing can remove either peer.
                let valid_end = x.start.min(y.start) + x.len().min(y.len());
                let len = end.min(valid_end).saturating_sub(start);
                let (peer_a, peer_b) = if intact || len == 0 {
                    (&[][..], &[][..])
                } else {
                    let i = x.start + (start - y.start);
                    let j = y.start + (start - x.start);
                    (
                        a.data.read(i..i + len, from_a)?,
                        b.data.read(j..j + len, from_b)?,
                    )
                };
                for (k, (&l, &r)) in left.iter().zip(right).enumerate() {
                    if l == r {
                        continue;
                    }
                    let kind = if intact {
                        Kind::IntactMove
                    } else if k < len && peer_a[k] == r && peer_b[k] == l {
                        Kind::ShiftedMatch
                    } else {
                        Kind::Unresolved
                    };
                    row.record(kind, start + k, 1);
                }
            }
        }
        for sample in &row.samples {
            let count = *row.counts.bucket(sample.kind);
            result.outside_overlap =
                result.outside_overlap.checked_sub(count).ok_or_else(|| {
                    io::Error::other("inconsistent positional counts during comparison")
                })?;
            *result.totals.bucket(sample.kind) += count;
        }
        result.sections.push(row);
    }
    result.totals.unresolved += result.outside_overlap;
    Ok(Some(result))
}
