//! Read-only file comparison. No build tools are invoked by this library.
//! All intervals are zero-based, half-open file offsets unless marked relative.
mod diff;
pub mod dwarf;
mod layout;
mod render;
pub mod verify;
pub use verify::{verify_bytes, verify_files};

use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read},
    ops::Range,
    path::Path,
};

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
    pub verification: Option<verify::Verification>,
}

#[derive(Serialize)]
pub struct Experiment {
    pub mapping_effect: Comparison,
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
    use std::fmt::Write;
    let mut hex = String::with_capacity(64);
    for byte in Sha256::digest(data) {
        write!(hex, "{byte:02x}").unwrap();
    }
    hex
}

/// Compare two regular files. Unsupported layouts keep the full positional scan.
pub fn compare_files(left: &Path, right: &Path, options: Options) -> io::Result<Comparison> {
    let a = read_file(left).map_err(|e| io::Error::new(e.kind(), format!("left input: {e}")))?;
    let b = read_file(right).map_err(|e| io::Error::new(e.kind(), format!("right input: {e}")))?;
    let mut result = compare_bytes(&a, &b, options);
    if options.paths {
        result.left.path = Some(left.display().to_string());
        result.right.path = Some(right.display().to_string());
    }
    Ok(result)
}

/// Compare slices without copying them. The file size limit applies to file I/O only.
pub fn compare_bytes(left: &[u8], right: &[u8], options: Options) -> Comparison {
    diff::compare(left, right, options)
}

fn read_file(path: &Path) -> io::Result<Vec<u8>> {
    if !fs::metadata(path)?.is_file() {
        return Err(io::Error::other("expected a regular file"));
    }
    let file = fs::File::open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > MAX_INPUT as u64 {
        return Err(io::Error::other(
            "expected a regular file of at most 256 MiB",
        ));
    }
    let mut data = Vec::with_capacity(meta.len() as usize);
    file.take(meta.len() + 1).read_to_end(&mut data)?;
    if data.len() as u64 != meta.len() {
        return Err(io::Error::other("file size changed during comparison"));
    }
    Ok(data)
}

impl Report {
    pub fn pair(pair: Comparison) -> Self {
        Self {
            tool_version: env!("CARGO_PKG_VERSION"),
            schema_version: 1,
            comparisons: vec![pair],
            experiment: None,
            verification: None,
        }
    }
    pub fn json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self)
    }
}
