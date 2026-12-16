//! Positional data and bounded, borrowed metadata for the format readers.
use crate::{MAX_INPUT, Options, layout::Layout};
use object::read::{ReadCache, ReadRef};
use sha2::{Digest, Sha256};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    ops::Range,
    path::Path,
    time::SystemTime,
};

pub const BLOCK: usize = 256 * 1024;
const METADATA: u64 = 32 * 1024 * 1024;
const LIMIT: u64 = 1 << 40;
pub const PARTIAL: &str =
    "Metadata exceeds the 32 MiB per-file cache budget. Format analysis is partial.";

pub struct Input<'a> {
    pub data: Source<'a>,
    pub layout: Layout,
    pub path: Option<String>,
}

pub enum Source<'a> {
    Memory(&'a [u8]),
    Disk(Box<Disk>),
}

pub struct Disk {
    file: File,
    size: usize,
    modified: Option<SystemTime>,
    cache: ReadCache<File>,
    seen: RefCell<BTreeSet<(u64, u64)>>,
    free: Cell<u64>,
    limited: Cell<bool>,
    failed: Cell<bool>,
}

impl<'a> Input<'a> {
    pub fn memory(bytes: &'a [u8]) -> Self {
        let data = Source::Memory(bytes);
        let layout = Layout::read(&data);
        Self {
            data,
            layout,
            path: None,
        }
    }

    pub fn open(path: &Path, label: &str, options: Options, stream: bool) -> io::Result<Self> {
        let data = Source::open(path, stream)
            .map_err(|e| io::Error::new(e.kind(), format!("{label} input: {e}")))?;
        let layout = Layout::read(&data);
        Ok(Self {
            data,
            layout,
            path: options.paths.then(|| path.display().to_string()),
        })
    }
}

impl Source<'_> {
    fn open(path: &Path, stream: bool) -> io::Result<Self> {
        if !fs::metadata(path)?.is_file() {
            return Err(io::Error::other("expected a regular file"));
        }
        let file = File::open(path)?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err(io::Error::other("expected a regular file"));
        }
        if !stream && meta.len() > MAX_INPUT as u64 {
            return Err(io::Error::other(
                "file exceeds 256 MiB. Use --stream for larger files",
            ));
        }
        if meta.len() > LIMIT || meta.len() > usize::MAX as u64 {
            return Err(io::Error::other(
                "file exceeds the streaming limit of 1 TiB or this host's address range",
            ));
        }
        Ok(Self::Disk(Box::new(Disk {
            size: meta.len() as usize,
            modified: meta.modified().ok(),
            cache: ReadCache::new(file.try_clone()?),
            file,
            seen: RefCell::new(BTreeSet::new()),
            free: Cell::new(METADATA),
            limited: Cell::new(false),
            failed: Cell::new(false),
        })))
    }

    pub fn len(&self) -> usize {
        match self {
            Self::Memory(data) => data.len(),
            Self::Disk(d) => d.size,
        }
    }

    pub fn limited(&self) -> bool {
        matches!(self, Self::Disk(d) if d.limited.get())
    }

    pub fn check(&self) -> io::Result<()> {
        if let Self::Disk(d) = self {
            if d.failed.get() {
                return Err(io::Error::other("metadata read failed"));
            }
            let now = d.file.metadata()?;
            if now.len() != d.size as u64 || now.modified().ok() != d.modified {
                return Err(io::Error::other("file changed during comparison"));
            }
        }
        Ok(())
    }

    /// Reads used for hashes, comparisons and previews bypass the metadata cache.
    pub fn read<'s>(&'s self, range: Range<usize>, buf: &'s mut Vec<u8>) -> io::Result<&'s [u8]> {
        if range.is_empty() {
            return Ok(&[]);
        }
        match self {
            Self::Memory(data) => Ok(&data[range]),
            Self::Disk(d) => {
                buf.resize(range.len(), 0);
                let mut file = &d.file;
                file.seek(SeekFrom::Start(range.start as u64))?;
                file.read_exact(buf)?;
                Ok(buf)
            }
        }
    }
}

// ReadCache keeps every request alive. Enforce the budget before it can
// allocate, including for oversized lengths taken from a malformed header.
impl<'a> ReadRef<'a> for &'a Source<'_> {
    fn len(self) -> Result<u64, ()> {
        Ok(Source::len(self) as u64)
    }

    fn read_bytes_at(self, offset: u64, size: u64) -> Result<&'a [u8], ()> {
        if offset
            .checked_add(size)
            .is_none_or(|end| end > self.len() as u64)
        {
            return Err(());
        }
        match self {
            Source::Memory(data) => data.read_bytes_at(offset, size),
            Source::Disk(d) => {
                let mut seen = d.seen.borrow_mut();
                if !seen.contains(&(offset, size)) {
                    let Some(left) = d.free.get().checked_sub(size) else {
                        d.limited.set(true);
                        return Err(());
                    };
                    d.free.set(left);
                    seen.insert((offset, size));
                }
                d.cache
                    .read_bytes_at(offset, size)
                    .inspect_err(|_| d.failed.set(true))
            }
        }
    }

    fn read_bytes_at_until(self, range: Range<u64>, delimiter: u8) -> Result<&'a [u8], ()> {
        let bytes =
            self.read_bytes_at(range.start, range.end.checked_sub(range.start).ok_or(())?)?;
        let i = bytes.iter().position(|&b| b == delimiter).ok_or(())?;
        Ok(&bytes[..i])
    }
}

/// Each raw position and its digest come from the same read. Verification
/// receives all four chunks together, including short and exhausted inputs.
pub fn scan<const N: usize>(
    inputs: [&Input<'_>; N],
    mut consume: impl FnMut(usize, [&[u8]; N]),
) -> io::Result<[String; N]> {
    let mut buffers = inputs.map(|_| Vec::new());
    let mut hashes = inputs.map(|_| Sha256::new());
    let len = inputs
        .iter()
        .map(|f| f.data.len())
        .max()
        .unwrap_or_default();
    for start in (0..len).step_by(BLOCK) {
        let mut blocks = [&[][..]; N];
        for (i, buf) in buffers.iter_mut().enumerate() {
            let data = &inputs[i].data;
            let end = data.len().min(start.saturating_add(BLOCK));
            let chunk = data.read(start..end, buf)?;
            hashes[i].update(chunk);
            blocks[i] = chunk;
        }
        consume(start, blocks);
    }
    Ok(hashes.map(|h| crate::hex(&h.finalize())))
}
