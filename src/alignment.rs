//! A second view of the same bytes. Never changes the positional mismatch count.
use crate::{
    Edit,
    input::{BLOCK, Source},
};
use serde::Serialize;
use std::{collections::HashMap, io, ops::Range};

const ANCHOR: usize = 16;
const WINDOW: usize = 16 * 1024;
const EXACT: usize = 256;
const EDIT_LIMIT: usize = 64;

#[derive(Serialize)]
pub struct Alignment {
    pub complete: bool,
    pub matched_bytes: usize,
    pub shifted_bytes: usize,
    pub edit_count: usize,
    pub edit_limit: usize,
    pub anchor_bytes: usize,
    pub lookahead_bytes: usize,
    pub segments: Vec<Segment>,
    pub warning: Option<&'static str>,
}

#[derive(Serialize)]
pub struct Segment {
    pub kind: &'static str,
    pub left: Range<usize>,
    pub right: Range<usize>,
}

impl Alignment {
    fn position(&self) -> [usize; 2] {
        self.segments
            .last()
            .map_or([0, 0], |s| [s.left.end, s.right.end])
    }

    fn push(&mut self, kind: &'static str, [x, y]: [usize; 2]) {
        let [a, b] = self.position();
        if a == x && b == y {
            return;
        }
        if kind == "equal" {
            debug_assert_eq!(x - a, y - b);
            self.matched_bytes += x - a;
            if a != b {
                self.shifted_bytes += x - a;
            }
            if let Some(prev) = self.segments.last_mut()
                && prev.kind == "equal"
            {
                prev.left.end = x;
                prev.right.end = y;
                return;
            }
        }
        self.segments.push(Segment {
            kind,
            left: a..x,
            right: b..y,
        });
    }

    fn edit(&mut self, end: [usize; 2]) -> bool {
        let from = self.position();
        if from == end {
            return true;
        }
        if self.edit_count >= EDIT_LIMIT {
            return false;
        }
        let kind = if from[0] == end[0] {
            "insertion"
        } else if from[1] == end[1] {
            "deletion"
        } else {
            "replacement"
        };
        self.push(kind, end);
        self.edit_count += 1;
        true
    }

    // Use an exact longest common subsequence only when its matrix is bounded.
    // On a tie, drop a byte from the left first for repeatable output.
    fn exact(&mut self, x: &[u8], y: &[u8]) -> bool {
        let width = y.len() + 1;
        let mut scores = vec![0u16; (x.len() + 1) * width];
        for i in (0..x.len()).rev() {
            for j in (0..y.len()).rev() {
                let p = i * width + j;
                scores[p] = if x[i] == y[j] {
                    1 + scores[p + width + 1]
                } else {
                    scores[p + width].max(scores[p + 1])
                };
            }
        }
        let [a, b] = self.position();
        let (mut i, mut j) = (0, 0);
        while i < x.len() && j < y.len() {
            let p = i * width + j;
            if x[i] == y[j] {
                if !self.edit([a + i, b + j]) {
                    return false;
                }
                i += 1;
                j += 1;
                self.push("equal", [a + i, b + j]);
            } else if scores[p + width] >= scores[p + 1] {
                i += 1;
            } else {
                j += 1;
            }
        }
        self.edit([a + x.len(), b + y.len()])
    }
}

// Keys are whole byte windows. Hash collisions alone never count as matches.
// Minimise total skipped bytes, then prefer the smaller left offset.
fn anchor(x: &[u8], y: &[u8]) -> Option<(usize, usize)> {
    let mut positions = HashMap::new();
    for (j, key) in y.windows(ANCHOR).enumerate() {
        positions.entry(key).or_insert(j);
    }
    let mut best = None;
    for (i, key) in x.windows(ANCHOR).enumerate() {
        if best.is_some_and(|(skip, _)| i >= skip) {
            break;
        }
        if let Some(&j) = positions.get(key) {
            let next = (i + j, i);
            if best.is_none_or(|prev| next < prev) {
                best = Some(next);
            }
        }
    }
    best.map(|(total, i)| (i, total - i))
}

fn suffix(a: &Source, b: &Source, skip: usize) -> io::Result<usize> {
    let mut confirmed = 0;
    let (mut x, mut y) = (Vec::new(), Vec::new());
    let available = a.len().min(b.len()) - skip;
    while confirmed < available {
        let n = BLOCK.min(available - confirmed);
        let end = a.len() - confirmed;
        let l = a.read(end - n..end, &mut x)?;
        let end = b.len() - confirmed;
        let r = b.read(end - n..end, &mut y)?;
        if l != r {
            confirmed += l
                .iter()
                .rev()
                .zip(r.iter().rev())
                .take_while(|(a, b)| a == b)
                .count();
            break;
        }
        confirmed += n;
    }
    Ok(confirmed)
}

pub(crate) fn analyze(
    a: &Source,
    b: &Source,
    prefix: usize,
    last_end: usize,
) -> io::Result<(Option<Edit>, Option<Alignment>)> {
    let sizes = [a.len(), b.len()];
    let suffix = if a.len() == b.len() {
        a.len() - last_end
    } else {
        suffix(a, b, prefix)?
    };
    let end = sizes.map(|len| len - suffix);
    if prefix == end[0].min(end[1]) {
        let kind = if a.len() < b.len() {
            "insertion"
        } else {
            "deletion"
        };
        return Ok((
            Some(Edit {
                kind,
                offset: prefix,
                length: a.len().abs_diff(b.len()),
            }),
            None,
        ));
    }
    let mut result = Alignment {
        complete: true,
        matched_bytes: 0,
        shifted_bytes: 0,
        edit_count: 0,
        edit_limit: EDIT_LIMIT,
        anchor_bytes: ANCHOR,
        lookahead_bytes: WINDOW,
        segments: Vec::new(),
        warning: None,
    };
    result.push("equal", [prefix, prefix]);
    let (mut x, mut y) = (Vec::new(), Vec::new());
    while result.position() != end {
        let [i, j] = result.position();
        let (m, n) = (end[0] - i, end[1] - j);
        if result.edit_count == EDIT_LIMIT {
            result.warning = Some("Alignment stopped at the 64-edit limit.");
            break;
        }
        if m == 0 || n == 0 {
            result.edit(end);
            break;
        }
        let l = a.read(i..i + m.min(WINDOW + ANCHOR), &mut x)?;
        let r = b.read(j..j + n.min(WINDOW + ANCHOR), &mut y)?;
        if m.max(n) <= EXACT {
            if !result.exact(l, r) {
                result.warning = Some("Alignment stopped at the 64-edit limit.");
            }
            break;
        }
        let Some((u, v)) = anchor(l, r) else {
            result.warning = Some("No matching 16-byte anchor within the 16 KiB search window.");
            break;
        };
        result.edit([i + u, j + v]);
        // Extend a verified anchor across any number of block boundaries.
        let (mut p, mut q) = (i + u + ANCHOR, j + v + ANCHOR);
        while p < end[0] && q < end[1] {
            let size = BLOCK.min(end[0] - p).min(end[1] - q);
            let l = a.read(p..p + size, &mut x)?;
            let r = b.read(q..q + size, &mut y)?;
            let matched = if l == r {
                size
            } else {
                l.iter().zip(r).take_while(|(a, b)| a == b).count()
            };
            p += matched;
            q += matched;
            if matched < size {
                break;
            }
        }
        result.push("equal", [p, q]);
    }
    if result.warning.is_some() {
        result.complete = false;
        result.push("unresolved", end);
    }
    result.push("equal", sizes);
    // A shared byte in two same-size replacements is weak evidence of a shift.
    let minimum_shifted = if a.len() == b.len() { 2 } else { 1 };
    let useful = result.shifted_bytes >= minimum_shifted || !result.complete;
    Ok((None, useful.then_some(result)))
}
