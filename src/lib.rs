//! Read-only file comparison. No build tools are invoked by this library.
//! All intervals are zero-based, half-open file offsets unless marked relative.
pub mod alignment;
pub mod attribution;
mod diff;
pub mod dwarf;
mod input;
mod layout;
pub mod linker;
mod render;
pub mod verify;
pub use verify::{verify_bytes, verify_files, verify_files_streaming};

use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{io, ops::Range, path::Path};

pub use diff::{PREVIEW_LIMIT, RANGE_LIMIT};
pub const MAX_INPUT: usize = 256 * 1024 * 1024;

/// Optional disclosures. Neither affects matching or hashing.
#[derive(Clone, Copy, Default)]
pub struct Options {
    pub paths: bool,
    pub bytes: bool,
}

#[derive(Serialize)]
pub struct Report {
    pub tool_version: &'static str,
    pub schema_version: u32,
    pub comparisons: Vec<Comparison>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub experiment: Option<Experiment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub linked_experiment: Option<LinkedExperiment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verification: Option<verify::Verification>,
}

#[derive(Serialize)]
pub struct LinkedExperiment {
    pub compiler: String,
    pub target: &'static str,
    pub driver: String,
    pub flags: Vec<&'static str>,
    pub original_mapping: &'static str,
    pub mapping: &'static str,
    pub source_sha256: String,
    pub changed_source_sha256: String,
    pub change: &'static str,
    pub original_path: Option<Range<usize>>,
    pub mapped_path: Option<Range<usize>>,
    pub root_bytes: usize,
    pub unexplained_bytes: usize,
}

#[derive(Serialize)]
pub struct Experiment {
    pub mapping_effect: Comparison,
    pub mapping_attribution: MappingAttribution,
    pub compiler: String,
    pub target: &'static str,
    pub flags: Vec<&'static str>,
    pub mapping: &'static str,
    pub source_sha256: String,
    pub changed_source_sha256: String,
    pub change: &'static str,
    pub root_matches: Vec<Range<usize>>,
    pub mapped_matches: Vec<Range<usize>>,
    pub root_bytes: usize,
    pub unexplained_bytes: usize,
}

/// Non-overlapping positional counts for the controlled, same-root rebuild.
#[derive(Serialize)]
pub struct MappingAttribution {
    pub string_table_bytes: usize,
    pub reference_bytes: usize,
    pub unexplained_bytes: usize,
}

#[derive(Serialize)]
pub struct Comparison {
    pub id: &'static str,
    pub identical: bool,
    pub left: FileInfo,
    pub right: FileInfo,
    pub different_bytes: usize,
    pub range_count: usize,
    pub range_limit: usize,
    pub hex_byte_limit: usize,
    pub omitted_ranges: usize,
    pub ranges: Vec<Difference>,
    pub sections: Vec<SectionDiff>,
    pub single_edit: Option<Edit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alignment: Option<alignment::Alignment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attribution: Option<attribution::Attribution>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub linker: Option<linker::Analysis>,
    pub finding: Finding,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dwarf: Option<dwarf::Analysis>,
}

#[derive(Serialize)]
pub struct FileInfo {
    pub size: usize,
    pub sha256: String,
    pub format: &'static str,
    pub warning: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

#[derive(Serialize)]
pub struct Difference {
    pub left: Option<Span>,
    pub right: Option<Span>,
}

impl Difference {
    pub fn extent(&self) -> &Span {
        self.left
            .as_ref()
            .or(self.right.as_ref())
            .expect("at least one side differs")
    }
}

#[derive(Serialize)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub region: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
}

#[derive(Serialize)]
pub struct SectionDiff {
    /// Display category. An executable section on either side takes precedence.
    pub kind: &'static str,
    pub name: String,
    pub left: Option<Range<usize>>,
    pub right: Option<Range<usize>>,
    pub status: &'static str,
    pub different_bytes: usize,
    /// Byte offset relative to each section's own start.
    pub first_change: Option<usize>,
}

#[derive(Serialize)]
pub struct Edit {
    pub kind: &'static str,
    pub offset: usize,
    pub length: usize,
}

#[derive(Serialize)]
pub struct Finding {
    pub status: &'static str,
    pub explanation: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subject: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alternative: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verification: Option<&'static str>,
}

impl Finding {
    pub fn new(status: &'static str, explanation: impl Into<String>) -> Self {
        Self {
            status,
            explanation: explanation.into(),
            subject: None,
            alternative: None,
            verification: None,
        }
    }
}

pub fn digest(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut hex = String::with_capacity(64);
    for byte in bytes {
        write!(hex, "{byte:02x}").unwrap();
    }
    hex
}

/// Compare regular files, retaining the default 256 MiB per-input guard.
pub fn compare_files(left: &Path, right: &Path, options: Options) -> io::Result<Comparison> {
    compare_paths(left, right, options, false)
}

/// Compare larger files in bounded blocks, up to 1 TiB per input.
pub fn compare_files_streaming(
    left: &Path,
    right: &Path,
    options: Options,
) -> io::Result<Comparison> {
    compare_paths(left, right, options, true)
}

fn compare_paths(
    left: &Path,
    right: &Path,
    options: Options,
    stream: bool,
) -> io::Result<Comparison> {
    let a = input::Input::open(left, "left", options, stream)?;
    let b = input::Input::open(right, "right", options, stream)?;
    diff::compare(&a, &b, options)
}

/// Compare slices without copying them. The file size limits apply to file I/O only.
pub fn compare_bytes(left: &[u8], right: &[u8], options: Options) -> Comparison {
    diff::compare(
        &input::Input::memory(left),
        &input::Input::memory(right),
        options,
    )
    .expect("slice comparison requires no file I/O")
}

impl Report {
    pub fn pair(pair: Comparison) -> Self {
        Self {
            tool_version: env!("CARGO_PKG_VERSION"),
            schema_version: 1,
            comparisons: vec![pair],
            experiment: None,
            linked_experiment: None,
            verification: None,
        }
    }
    pub fn json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self)
    }
}
