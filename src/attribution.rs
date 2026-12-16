//! Account for a mismatch only inside the intersection of the two physical
//! ranges of a matched section. A position belongs to at most one such pair.
use crate::{
    SectionDiff,
    dwarf::{Analysis, Encoding},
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
    pub outside: Outside,
    pub sections: Vec<SectionImpact>,
}

#[derive(Default, Serialize)]
pub struct Outside {
    pub eof: usize,
    pub non_section: usize,
    pub section_edge: usize,
    pub cross_section: usize,
}

impl Outside {
    pub(crate) fn record(&mut self, a: Option<&Region>, b: Option<&Region>, count: usize) {
        match (a, b) {
            (None, _) | (_, None) => self.eof += count,
            (Some(x), Some(y)) if !x.section && !y.section => self.non_section += count,
            (Some(x), Some(y)) if x.section != y.section => self.section_edge += count,
            (Some(x), Some(y)) if x.name != y.name => self.cross_section += count,
            _ => (),
        }
    }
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
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub encodings: Vec<Encoding>,
}

#[derive(Serialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    StringTable,
    Reference,
    MovedReference,
    IntactMove,
    ShiftedMatch,
    Content,
    Unresolved,
}

#[derive(Default, Serialize)]
pub struct Counts {
    pub string_table: usize,
    pub reference: usize,
    pub intact_move: usize,
    pub shifted_match: usize,
    pub moved_reference: usize,
    pub content: usize,
    pub unresolved: usize,
}

impl Counts {
    fn bucket(&mut self, kind: Kind) -> &mut usize {
        match kind {
            Kind::StringTable => &mut self.string_table,
            Kind::Reference => &mut self.reference,
            Kind::MovedReference => &mut self.moved_reference,
            Kind::IntactMove => &mut self.intact_move,
            Kind::ShiftedMatch => &mut self.shifted_match,
            Kind::Content => &mut self.content,
            Kind::Unresolved => &mut self.unresolved,
        }
    }
}

impl SectionImpact {
    fn record(&mut self, kind: Kind, offset: usize, count: usize) -> Option<&mut Sample> {
        let total = self.counts.bucket(kind);
        let first = *total == 0;
        *total += count;
        if !first {
            return None;
        }
        self.samples.push(Sample {
            kind,
            offset,
            encodings: Vec::new(),
        });
        self.samples.last_mut()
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
    outside: Outside,
    dwarf: Option<&mut Analysis>,
) -> io::Result<Option<Attribution>> {
    if sections.is_empty() || different == 0 {
        return Ok(None);
    }
    let mut encodings = Vec::new();
    let mut table = None;
    if let Some(d) = dwarf {
        if d.table_delta.is_some() {
            table = Some(if a.layout.format == "ELF 64" {
                ".debug_str"
            } else {
                "__DWARF,__debug_str"
            });
        }
        for group in &mut d.references {
            encodings.extend(std::mem::take(&mut group.encodings));
        }
        encodings.sort_unstable_by_key(|e| e.left.start);
    }
    let mut ordered: Vec<_> = sections
        .iter()
        .filter_map(|s| Some((s, s.left.as_ref()?, s.right.as_ref()?)))
        .collect();
    ordered.sort_by_key(|(_, x, _)| x.start);
    let mut result = Attribution {
        totals: Counts::default(),
        outside_overlap: different,
        outside,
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
        let first = encodings.partition_point(|e| e.left.start < x.start);
        let last = encodings.partition_point(|e| e.left.start < x.end);
        let links = &encodings[first..last];
        if row.shift == 0 && links.is_empty() {
            // At equal starts the scan already knows this count. Length-only
            // differences fall outside the overlap and can touch unrelated data.
            let count = section.different_bytes - x.len().abs_diff(y.len());
            if count > 0 {
                let kind = if table == Some(section.name.as_str()) {
                    Kind::StringTable
                } else {
                    Kind::Content
                };
                row.record(kind, x.start + section.first_change.unwrap(), count);
            }
        } else if !overlap.is_empty() {
            let pair = Pair {
                a,
                b,
                x,
                y,
                links,
                intact: section.different_bytes == 0,
            };
            pair.classify(&mut row, overlap, &mut buffers)?;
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
    let other = &result.outside;
    if result.outside_overlap
        != other.eof + other.non_section + other.cross_section + other.section_edge
    {
        return Err(io::Error::other(
            "section counts disagree with positional scan",
        ));
    }
    result.totals.unresolved += result.outside_overlap;
    Ok(Some(result))
}

struct Pair<'a> {
    a: &'a Input<'a>,
    b: &'a Input<'a>,
    x: &'a Range<usize>,
    y: &'a Range<usize>,
    links: &'a [Encoding],
    intact: bool,
}

impl Pair<'_> {
    // The parser checked the decoded offsets, table delta and target bytes.
    // Also require this exact byte within the corresponding physical field.
    fn linked(&self, left: usize, right: usize) -> Option<&Encoding> {
        let i = self.links.partition_point(|e| e.left.start <= left);
        self.links[..i]
            .last()
            .filter(|e| left < e.left.end && e.right.start + (left - e.left.start) == right)
    }

    fn classify(
        &self,
        row: &mut SectionImpact,
        overlap: Range<usize>,
        buffers: &mut [Vec<u8>; 4],
    ) -> io::Result<()> {
        let [u, v, from_a, from_b] = buffers;
        let (x, y) = (self.x, self.y);
        for start in (overlap.start..overlap.end).step_by(BLOCK) {
            let end = start + BLOCK.min(overlap.end - start);
            let left = self.a.data.read(start..end, u)?;
            let right = self.b.data.read(start..end, v)?;
            if left == right {
                continue;
            }
            // For p in the overlap, B[p] maps back to A[p-shift] and
            // A[p] maps to B[p+shift]. Resizing can remove either peer.
            let valid_end = x.start.min(y.start) + x.len().min(y.len());
            let len = end.min(valid_end).saturating_sub(start);
            let i = x.start + (start - y.start);
            let j = y.start + (start - x.start);
            let (peer_a, peer_b) = if row.shift == 0 || self.intact || len == 0 {
                (&[][..], &[][..])
            } else {
                (
                    self.a.data.read(i..i + len, from_a)?,
                    self.b.data.read(j..j + len, from_b)?,
                )
            };
            for (k, (&l, &r)) in left.iter().zip(right).enumerate() {
                if l == r {
                    continue;
                }
                let p = start + k;
                let kind = if row.shift == 0 {
                    if self.linked(p, p).is_some() {
                        Kind::Reference
                    } else {
                        Kind::Content
                    }
                } else if self.intact {
                    Kind::IntactMove
                } else if k >= len {
                    Kind::Unresolved
                } else if peer_a[k] == r && peer_b[k] == l {
                    Kind::ShiftedMatch
                } else if (peer_a[k] == r || self.linked(i + k, p).is_some())
                    && (peer_b[k] == l || self.linked(p, j + k).is_some())
                {
                    Kind::MovedReference
                } else {
                    Kind::Unresolved
                };
                if let Some(sample) = row.record(kind, p, 1) {
                    match kind {
                        Kind::Reference => sample.encodings.extend(self.linked(p, p).cloned()),
                        Kind::MovedReference => {
                            if peer_a[k] != r {
                                sample.encodings.extend(self.linked(i + k, p).cloned());
                            }
                            if peer_b[k] != l {
                                sample.encodings.extend(self.linked(p, j + k).cloned());
                            }
                        }
                        _ => (),
                    }
                }
            }
        }
        Ok(())
    }
}
