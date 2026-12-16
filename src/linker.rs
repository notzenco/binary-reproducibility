//! Evidence from the linker's output fields. A matching identifier is never a verdict.
use crate::{
    Finding, SectionDiff,
    input::{BLOCK, Input},
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{io, ops::Range};

#[derive(Default)]
pub(crate) struct Metadata {
    pub linked: bool,
    pub identifier: Slot,
    pub signature: Slot,
}

#[derive(Default)]
pub(crate) enum Slot {
    #[default]
    Absent,
    Found(Range<usize>, &'static str),
    Invalid(&'static str),
}

impl Slot {
    pub fn record(&mut self, span: Range<usize>, source: &'static str) {
        *self = match self {
            Self::Absent => Self::Found(span, source),
            Self::Found(old, origin)
                if *old == span && *origin == "SHT_NOTE" && source == "PT_NOTE" =>
            {
                Self::Found(span, "SHT_NOTE + PT_NOTE")
            }
            Self::Invalid(reason) => Self::Invalid(reason),
            _ => Self::Invalid("Multiple records for this field. No unique payload."),
        };
    }

    fn location(&self) -> Option<Location> {
        match self {
            Self::Found(span, source) => Some(Location {
                span: span.clone(),
                source,
                sha256: String::new(),
            }),
            _ => None,
        }
    }
}

#[derive(Serialize)]
pub struct Analysis {
    pub identifier: Field,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signature: Option<Field>,
    pub code_status: &'static str,
    /// Positions outside comparable, same-interval linker payloads.
    pub other_bytes: usize,
}

#[derive(Serialize)]
pub struct Field {
    pub kind: &'static str,
    pub status: &'static str,
    pub left: Option<Location>,
    pub right: Option<Location>,
    pub warnings: Vec<String>,
    pub at_offsets: usize,
    pub first_mismatch: Option<usize>,
}

#[derive(Serialize)]
pub struct Location {
    pub source: &'static str,
    pub span: Range<usize>,
    pub sha256: String,
}

fn field(kind: &'static str, inputs: [&Input; 2], slots: [&Slot; 2]) -> io::Result<Field> {
    let mut warnings = Vec::new();
    for (side, slot) in ["A", "B"].into_iter().zip(slots) {
        if let Slot::Invalid(reason) = slot {
            warnings.push(format!("{side} · {kind} · {reason}"));
        }
    }
    let [mut left, mut right] = slots.map(Slot::location);
    let [a, b] = [&left, &right].map(|s| s.as_ref().map_or(0..0, |v| v.span.clone()));
    let mut hashes = [Sha256::new(), Sha256::new()];
    let (mut u, mut v) = (Vec::new(), Vec::new());
    let mut equal = a.len() == b.len();
    let mut at_offsets = 0;
    let mut first_mismatch = None;
    for pos in (0..a.len().max(b.len())).step_by(BLOCK) {
        let part =
            |r: &Range<usize>| r.start + pos.min(r.len())..r.start + (pos + BLOCK).min(r.len());
        let l = inputs[0].data.read(part(&a), &mut u)?;
        let r = inputs[1].data.read(part(&b), &mut v)?;
        hashes[0].update(l);
        hashes[1].update(r);
        if l != r {
            equal = false;
            // A moved or resized payload can overlap unrelated bytes.
            if a == b {
                for (i, (x, y)) in l.iter().zip(r).enumerate() {
                    if x != y {
                        at_offsets += 1;
                        first_mismatch.get_or_insert(a.start + pos + i);
                    }
                }
            }
        }
    }
    for (location, hash) in [&mut left, &mut right].into_iter().zip(hashes) {
        if let Some(loc) = location {
            loc.sha256 = crate::hex(&hash.finalize());
        }
    }
    let status = match (&left, &right) {
        _ if !warnings.is_empty() => "unavailable",
        (None, None) => "absent",
        (None, _) => "right_only",
        (_, None) => "left_only",
        _ if equal => "equal",
        _ => "changed",
    };
    Ok(Field {
        kind,
        status,
        left,
        right,
        warnings,
        at_offsets,
        first_mismatch,
    })
}

pub(crate) fn analyze(
    a: &Input,
    b: &Input,
    sections: &[SectionDiff],
    total: usize,
) -> io::Result<Option<Analysis>> {
    let sides = [&a.layout.linker, &b.layout.linker];
    if a.layout.format != b.layout.format
        || sides.iter().all(|m| {
            !m.linked && matches!(m.identifier, Slot::Absent) && matches!(m.signature, Slot::Absent)
        })
    {
        return Ok(None);
    }
    let kind = if a.layout.format == "ELF 64" {
        "GNU build ID"
    } else {
        "LC_UUID"
    };
    let identifier = field(kind, [a, b], sides.map(|s| &s.identifier))?;
    let signature = if sides.iter().all(|s| matches!(s.signature, Slot::Absent)) {
        None
    } else {
        Some(field(
            "LC_CODE_SIGNATURE",
            [a, b],
            sides.map(|s| &s.signature),
        )?)
    };
    let classified = identifier.at_offsets + signature.as_ref().map_or(0, |s| s.at_offsets);
    let other_bytes = total
        .checked_sub(classified)
        .ok_or_else(|| io::Error::other("linker evidence exceeds raw mismatch count"))?;
    let mut code_status = "unavailable";
    for section in sections.iter().filter(|s| s.kind == "code") {
        let executable = |i: &Input, span: &Option<Range<usize>>| {
            span.as_ref()
                .and_then(|s| i.layout.at(s.start))
                .is_some_and(|r| r.executable)
        };
        if section.different_bytes != 0
            || !executable(a, &section.left)
            || !executable(b, &section.right)
        {
            code_status = "changed";
            break;
        }
        code_status = "unchanged";
    }
    Ok(Some(Analysis {
        identifier,
        signature,
        code_status,
        other_bytes,
    }))
}

impl Analysis {
    pub(crate) fn finding(&self, total: usize) -> Option<Finding> {
        let id = &self.identifier;
        let detail = match id.status {
            "changed" if id.at_offsets == total => format!(
                "Every differing position is inside {}. Relink the same inputs with fixed linker settings to test the cause.",
                id.kind
            ),
            "changed" => format!(
                "{} changed. {} differing positions fall outside comparable linker fields. Check the link inputs and flags.",
                id.kind, self.other_bytes
            ),
            "equal" => format!(
                "{} matches, but file bytes differ. Compare the other regions before drawing a conclusion.",
                id.kind
            ),
            _ => return None,
        };
        Some(Finding::new("observation", detail))
    }
}
