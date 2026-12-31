//! Read-only ISO 9660 disc image backend (`.iso`).
//!
//! Supported:
//! - Primary volume descriptor (plain ISO 9660 names, `;version`
//!   suffixes stripped) and Joliet supplementary volume descriptors
//!   (UCS-2 names) when present.
//! - Basic Rock Ridge: `NM` alternate names (including `CE`
//!   continuation areas) and `SL` symlink marking. When Rock Ridge
//!   names are present they win over Joliet, because they preserve
//!   case and long names on Linux-authored images; otherwise Joliet
//!   wins over plain ISO 9660, because it preserves long Unicode
//!   names on Windows-authored images.
//! - Multi-extent files (and directories): consecutive directory
//!   records with the multi-extent flag are merged, so files larger
//!   than 4 GiB stored as several extents extract as one file.
//! - Streaming extraction through the shared [`ExtractCtx`], so
//!   progress, pause/cancel, conflict policies, selection, resume
//!   state and zip-slip path sanitization behave exactly like the
//!   other backends. File data is never loaded into memory whole.
//!
//! Not supported (reported, never silently misread):
//! - UDF-only images (no ISO 9660 bridge): listing fails with an
//!   `Unsupported` error naming UDF. Bridge images that carry both
//!   UDF and ISO 9660/Joliet trees are read through the ISO tree, so
//!   files that exist only in the UDF tree are not shown.
//! - Interleaved (XA) file extents: listed with their true size,
//!   but extraction/test/read of such an entry fails per-entry.
//! - Rock Ridge relocated directories (`CL`/`RE`): the real files
//!   still extract, under the `RR_MOVED` directory that holds them,
//!   instead of under the placeholder name in the parent directory.
//! - Symlinks are listed (method label says so) and extracted as
//!   empty files; link targets are never created, which keeps
//!   extraction safe on Windows and prevents link-based escapes.
//! - Raw 2352-byte sector images (`.bin` style) and El Torito boot
//!   images as separate entries. Boot files that also appear in the
//!   ISO directory tree list and extract normally.
//! - Creating or modifying ISO images: ISO is read-only here.

use std::collections::HashSet;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::common::ExtractCtx;
use crate::error::{EngineError, Result};
use crate::types::{
    ArchiveFormat, ArchiveInfo, ConflictCb, EntryInfo, ExtractOptions, ExtractReport,
    ProgressCb, TestReport,
};
use crate::util::{civil_to_unix, normalize_entry_name, safe_join, sanitize_entry_path};

/// Volume descriptors start at logical sector 16, always addressed in
/// 2048-byte units regardless of the image's logical block size.
const VD_SECTOR: u64 = 16;
const VD_SECTOR_SIZE: u64 = 2048;
/// Upper bound on descriptor sectors scanned (primary, supplementary,
/// boot, terminator and the UDF volume recognition sequence all live
/// in the first few; the cap only guards against corrupt images).
const MAX_VD_SECTORS: u64 = 256;
const MAX_DEPTH: usize = 64;
const MAX_ENTRIES: usize = 4_000_000;
/// A single directory extent larger than this is treated as corrupt
/// rather than allocated. 256 MiB of directory records is millions of
/// entries, far beyond real images.
const MAX_DIR_EXTENT_BYTES: u64 = 256 * 1024 * 1024;

const FLAG_DIRECTORY: u8 = 0x02;
const FLAG_ASSOCIATED: u8 = 0x04;
const FLAG_MULTI_EXTENT: u8 = 0x80;

#[derive(Debug, Clone, Copy)]
struct Extent {
    offset: u64,
    len: u64,
}

#[derive(Debug, Clone)]
struct IsoEntry {
    info: EntryInfo,
    extents: Vec<Extent>,
    interleaved: bool,
    symlink: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TreeKind {
    Primary,
    Joliet,
}

#[derive(Debug, Clone)]
struct VolumeDesc {
    kind: TreeKind,
    block_size: u64,
    root: RawRecord,
}

#[derive(Debug, Clone)]
struct RawRecord {
    extent_loc: u32,
    data_len: u32,
    ext_attr_len: u8,
    flags: u8,
    unit_size: u8,
    gap_size: u8,
    date: [u8; 7],
    name: Vec<u8>,
    system_use: Vec<u8>,
}

impl RawRecord {
    fn is_dir(&self) -> bool {
        self.flags & FLAG_DIRECTORY != 0
    }
    fn extent(&self, block_size: u64) -> Extent {
        Extent {
            offset: (self.extent_loc as u64 + self.ext_attr_len as u64) * block_size,
            len: self.data_len as u64,
        }
    }
}

struct IsoImage {
    entries: Vec<IsoEntry>,
}

impl IsoImage {
    fn info(&self) -> ArchiveInfo {
        ArchiveInfo {
            format: ArchiveFormat::Iso,
            entries: self.entries.iter().map(|e| e.info.clone()).collect(),
            comment: None,
            total_size: 0,
            total_packed: 0,
        }
        .finish()
    }
}

// ---------------------------------------------------------------------------
// Volume descriptor scanning
// ---------------------------------------------------------------------------

fn read_exact_at(file: &mut File, offset: u64, buf: &mut [u8]) -> io::Result<()> {
    file.seek(SeekFrom::Start(offset))?;
    file.read_exact(buf)
}

/// Scan the volume descriptor sequence. Returns the primary and
/// Joliet supplementary descriptors (either may be absent) plus
/// whether a UDF volume recognition sequence was seen.
fn scan_volume_descriptors(
    file: &mut File,
    file_len: u64,
) -> Result<(Option<VolumeDesc>, Option<VolumeDesc>, bool)> {
    let mut primary: Option<VolumeDesc> = None;
    let mut joliet: Option<VolumeDesc> = None;
    let mut udf = false;
    let mut sector = vec![0u8; VD_SECTOR_SIZE as usize];
    for i in 0..MAX_VD_SECTORS {
        let offset = (VD_SECTOR + i) * VD_SECTOR_SIZE;
        if offset + VD_SECTOR_SIZE > file_len {
            break;
        }
        if read_exact_at(file, offset, &mut sector).is_err() {
            break;
        }
        let ident = &sector[1..6];
        if ident == b"NSR02" || ident == b"NSR03" {
            udf = true;
            continue;
        }
        if ident == b"BEA01" || ident == b"TEA01" {
            // UDF volume recognition sequence brackets; keep scanning
            // in case an ISO 9660 bridge descriptor follows.
            continue;
        }
        if ident != b"CD001" {
            break;
        }
        let desc_type = sector[0];
        match desc_type {
            1 | 2 => {
                let kind = if desc_type == 1 {
                    TreeKind::Primary
                } else {
                    // Supplementary descriptors are only usable here
                    // when they are Joliet (UCS-2 escape sequences
                    // %/@, %/C or %/E at offset 88).
                    let esc = &sector[88..91];
                    if !(esc[0] == 0x25 && esc[1] == 0x2F && matches!(esc[2], 0x40 | 0x43 | 0x45))
                    {
                        continue;
                    }
                    TreeKind::Joliet
                };
                let slot = match kind {
                    TreeKind::Primary => &mut primary,
                    TreeKind::Joliet => &mut joliet,
                };
                if slot.is_none() {
                    if let Some(root) = parse_dir_record(&sector[156..]) {
                        *slot = Some(VolumeDesc {
                            kind,
                            block_size: logical_block_size(&sector),
                            root,
                        });
                    }
                }
            }
            255 => break,
            // Boot record (0), volume partition (3) and anything else:
            // not a directory tree, keep scanning for one that is.
            _ => continue,
        }
    }
    Ok((primary, joliet, udf))
}

fn logical_block_size(sector: &[u8]) -> u64 {
    let raw = u16::from_le_bytes([sector[128], sector[129]]) as u64;
    if (512..=65536).contains(&raw) && raw.is_power_of_two() {
        raw
    } else {
        2048
    }
}

// ---------------------------------------------------------------------------
// Directory records
// ---------------------------------------------------------------------------

/// Parse one directory record at the start of `bytes`. Returns the
/// record and its total length, or `None` when the bytes cannot hold
/// a valid record.
fn parse_dir_record(bytes: &[u8]) -> Option<RawRecord> {
    let len = *bytes.first()? as usize;
    if len < 34 || len > bytes.len() {
        return None;
    }
    let rec = &bytes[..len];
    let name_len = rec[32] as usize;
    if 33 + name_len > len {
        return None;
    }
    let name = rec[33..33 + name_len].to_vec();
    // System use area follows the name plus a padding byte when the
    // name length is even.
    let su_start = 33 + name_len + if name_len % 2 == 0 { 1 } else { 0 };
    let system_use = if su_start < len {
        rec[su_start..].to_vec()
    } else {
        Vec::new()
    };
    let mut date = [0u8; 7];
    date.copy_from_slice(&rec[18..25]);
    Some(RawRecord {
        extent_loc: u32::from_le_bytes([rec[2], rec[3], rec[4], rec[5]]),
        data_len: u32::from_le_bytes([rec[10], rec[11], rec[12], rec[13]]),
        ext_attr_len: rec[1],
        flags: rec[25],
        unit_size: rec[26],
        gap_size: rec[27],
        date,
        name,
        system_use,
    })
}

fn record_date_unix(date: &[u8; 7]) -> Option<i64> {
    let year = 1900 + date[0] as i64;
    let (month, day, hour, min, sec) = (
        date[1] as u32,
        date[2] as u32,
        date[3] as u32,
        date[4] as u32,
        date[5] as u32,
    );
    if month == 0 || day == 0 {
        return None;
    }
    // Byte 6 is the offset from GMT in 15-minute intervals, signed,
    // positive east of Greenwich; the recorded time is local time.
    let tz_quarters = date[6] as i8 as i64;
    let local = civil_to_unix(year, month, day, hour, min, sec)?;
    Some(local - tz_quarters * 900)
}

/// Strip a trailing `;version` suffix (and the bare trailing dot it
/// can leave behind, as in `FILE.;1`).
fn strip_version(name: &str) -> String {
    if let Some(idx) = name.rfind(';') {
        let suffix = &name[idx + 1..];
        if !suffix.is_empty() && suffix.chars().all(|c| c.is_ascii_digit()) {
            let mut base = &name[..idx];
            if base.ends_with('.') {
                base = &base[..base.len() - 1];
            }
            return base.to_string();
        }
    }
    name.to_string()
}

/// Make one path component safe to list and extract: separators and
/// control characters become `_`, `.`/`..`/all-dot names can never
/// traverse, and trailing dots/spaces (which Windows strips anyway)
/// are removed so the listed path matches the extracted path.
fn sanitize_component(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| {
            if c == '/' || c == '\\' || (c as u32) < 0x20 || c as u32 == 0x7F {
                '_'
            } else {
                c
            }
        })
        .collect();
    while out.ends_with('.') || out.ends_with(' ') {
        out.pop();
    }
    if out.is_empty() {
        "_".to_string()
    } else {
        out
    }
}

fn decode_plain_name(raw: &[u8]) -> String {
    let text = String::from_utf8_lossy(raw);
    sanitize_component(&strip_version(text.trim_end()))
}

fn decode_joliet_name(raw: &[u8]) -> String {
    let units: Vec<u16> = raw
        .chunks_exact(2)
        .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
        .collect();
    let text = String::from_utf16_lossy(&units);
    sanitize_component(&strip_version(text.trim_end()))
}

// ---------------------------------------------------------------------------
// Rock Ridge / SUSP system use parsing (basic: NM, CE, SL)
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Susp {
    nm: Option<Vec<u8>>,
    symlink: bool,
}

fn parse_susp(
    file: &mut File,
    file_len: u64,
    block_size: u64,
    area: &[u8],
    depth: usize,
    out: &mut Susp,
) {
    if depth > 4 {
        return;
    }
    let mut pos = 0usize;
    while pos + 4 <= area.len() {
        let sig = &area[pos..pos + 2];
        let len = area[pos + 2] as usize;
        if len < 4 || pos + len > area.len() {
            break;
        }
        let entry = &area[pos..pos + len];
        match sig {
            b"NM" if len >= 5 => {
                let flags = entry[4];
                // Flags 2 (current) and 4 (parent) carry no name
                // bytes; flag 1 means the name continues in the
                // next NM entry, which plain concatenation handles.
                if flags & 0x06 == 0 {
                    out.nm
                        .get_or_insert_with(Vec::new)
                        .extend_from_slice(&entry[5..]);
                }
            }
            b"SL" => out.symlink = true,
            b"CE" if len >= 28 => {
                // Block location, offset and length are both-endian
                // 32-bit fields (8 bytes each); read the little-endian
                // halves at offsets 4, 12 and 20.
                let block = u32::from_le_bytes([entry[4], entry[5], entry[6], entry[7]]) as u64;
                let offset =
                    u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as u64;
                let length =
                    u32::from_le_bytes([entry[20], entry[21], entry[22], entry[23]]) as u64;
                // Continuation areas are addressed in logical
                // blocks. A bogus CE is ignored rather than failing
                // the whole listing.
                let start = block * block_size + offset;
                if length <= 1024 * 1024 && start + length <= file_len {
                    let mut buf = vec![0u8; length as usize];
                    if read_exact_at(file, start, &mut buf).is_ok() {
                        parse_susp(file, file_len, block_size, &buf, depth + 1, out);
                    }
                }
            }
            _ => {}
        }
        pos += len;
    }
}

// ---------------------------------------------------------------------------
// Tree walking
// ---------------------------------------------------------------------------

struct Tree {
    entries: Vec<IsoEntry>,
    used_rock_ridge_names: bool,
}

struct Walker<'a> {
    file: &'a mut File,
    file_len: u64,
    block_size: u64,
    kind: TreeKind,
    entries: Vec<IsoEntry>,
    used_rock_ridge_names: bool,
    visited_dirs: HashSet<(u64, u64)>,
}

impl Walker<'_> {
    fn read_dir_extent(&mut self, extent: Extent) -> Result<Vec<u8>> {
        if extent.len > MAX_DIR_EXTENT_BYTES {
            return Err(EngineError::corrupt(format!(
                "iso: directory extent of {} bytes is implausibly large",
                extent.len
            )));
        }
        if extent.offset + extent.len > self.file_len {
            return Err(EngineError::corrupt(
                "iso: directory extent extends past the end of the image (truncated ISO?)",
            ));
        }
        let mut buf = vec![0u8; extent.len as usize];
        read_exact_at(self.file, extent.offset, &mut buf)
            .map_err(|e| EngineError::corrupt(format!("iso: cannot read directory: {e}")))?;
        Ok(buf)
    }

    /// Collect the direct children of one directory (multi-extent
    /// records merged), without recursing.
    fn read_children(&mut self, dir_extents: &[Extent]) -> Result<Vec<IsoEntry>> {
        let mut children: Vec<IsoEntry> = Vec::new();
        // A file split over several extents appears as consecutive
        // records with the same name; all but the last carry the
        // multi-extent flag.
        let mut pending: Option<(Vec<u8>, bool, IsoEntry)> = None;
        let finish_pending = |pending: &mut Option<(Vec<u8>, bool, IsoEntry)>,
                                  children: &mut Vec<IsoEntry>| {
            if let Some((_, _, entry)) = pending.take() {
                children.push(entry);
            }
        };

        for extent in dir_extents {
            let data = self.read_dir_extent(*extent)?;
            let mut pos = 0usize;
            while pos < data.len() {
                if data[pos] == 0 {
                    // Records never cross a logical block boundary;
                    // zero bytes pad to the next block.
                    let block = self.block_size as usize;
                    pos = (pos / block + 1) * block;
                    continue;
                }
                let rec_len = data[pos] as usize;
                let Some(rec) = parse_dir_record(&data[pos..]) else {
                    return Err(EngineError::corrupt(format!(
                        "iso: malformed directory record at offset {pos}"
                    )));
                };
                pos += rec_len;

                // "." and ".." self/parent records.
                if rec.name == [0] || rec.name == [1] {
                    continue;
                }
                if rec.flags & FLAG_ASSOCIATED != 0 {
                    // Associated files (e.g. resource forks) are not
                    // regular entries.
                    continue;
                }
                // Hidden-flag entries still list, like other backends.

                let mut susp = Susp::default();
                if self.kind == TreeKind::Primary && !rec.system_use.is_empty() {
                    parse_susp(
                        self.file,
                        self.file_len,
                        self.block_size,
                        &rec.system_use,
                        0,
                        &mut susp,
                    );
                }
                let component = match (&susp.nm, self.kind) {
                    (Some(nm), TreeKind::Primary) if !nm.is_empty() => {
                        self.used_rock_ridge_names = true;
                        sanitize_component(&String::from_utf8_lossy(nm))
                    }
                    (_, TreeKind::Joliet) => decode_joliet_name(&rec.name),
                    _ => decode_plain_name(&rec.name),
                };
                let is_dir = rec.is_dir();
                let entry_extent = rec.extent(self.block_size);
                let multi = rec.flags & FLAG_MULTI_EXTENT != 0;

                // Merge into a pending multi-extent entry when this
                // record continues it.
                let continues = matches!(
                    &pending,
                    Some((raw_name, pending_is_dir, _))
                        if *raw_name == rec.name && *pending_is_dir == is_dir
                );
                if continues {
                    let (_, _, entry) = pending.as_mut().expect("checked above");
                    entry.extents.push(entry_extent);
                    entry.info.size += rec.data_len as u64;
                    entry.info.packed_size = entry.info.size;
                    if !multi {
                        finish_pending(&mut pending, &mut children);
                    }
                    continue;
                }
                // A pending entry that is not continued by this
                // record was malformed (missing final extent); keep
                // what was read rather than dropping the file.
                finish_pending(&mut pending, &mut children);

                let entry = IsoEntry {
                    info: EntryInfo {
                        path: component,
                        size: if is_dir { 0 } else { rec.data_len as u64 },
                        packed_size: if is_dir { 0 } else { rec.data_len as u64 },
                        is_dir,
                        modified: record_date_unix(&rec.date),
                        method: String::new(), // filled in after tree choice
                        encrypted: false,
                        crc32: None,
                    },
                    extents: vec![entry_extent],
                    interleaved: rec.unit_size != 0 || rec.gap_size != 0,
                    symlink: susp.symlink,
                };
                if multi {
                    pending = Some((rec.name.clone(), is_dir, entry));
                } else {
                    children.push(entry);
                }
            }
        }
        finish_pending(&mut pending, &mut children);
        Ok(children)
    }

    fn walk(&mut self, dir_extents: &[Extent], prefix: &str, depth: usize) -> Result<()> {
        if depth > MAX_DEPTH {
            return Err(EngineError::corrupt(
                "iso: directory nesting is implausibly deep (corrupt image?)",
            ));
        }
        if let Some(first) = dir_extents.first() {
            if first.len > 0 && !self.visited_dirs.insert((first.offset, first.len)) {
                // Directory cycle: list the entry (already done by
                // the caller) but never descend twice.
                return Ok(());
            }
        }
        let children = self.read_children(dir_extents)?;
        for mut child in children {
            if self.entries.len() >= MAX_ENTRIES {
                return Err(EngineError::corrupt(
                    "iso: implausibly many directory entries (corrupt image?)",
                ));
            }
            let name = std::mem::take(&mut child.info.path);
            child.info.path = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            let child_extents = child.extents.clone();
            let child_path = child.info.path.clone();
            let is_dir = child.info.is_dir;
            // Directory size is reported as 0 by convention; the
            // merged multi-extent size only matters for files. The
            // extents themselves still drive the recursion.
            if is_dir {
                child.info.size = 0;
                child.info.packed_size = 0;
            }
            self.entries.push(child);
            if is_dir {
                self.walk(&child_extents, &child_path, depth + 1)?;
            }
        }
        Ok(())
    }
}

fn walk_tree(file: &mut File, file_len: u64, vd: &VolumeDesc) -> Result<Tree> {
    let mut walker = Walker {
        file,
        file_len,
        block_size: vd.block_size,
        kind: vd.kind,
        entries: Vec::new(),
        used_rock_ridge_names: false,
        visited_dirs: HashSet::new(),
    };
    let root_extent = vd.root.extent(vd.block_size);
    walker.walk(&[root_extent], "", 0)?;
    Ok(Tree {
        entries: walker.entries,
        used_rock_ridge_names: walker.used_rock_ridge_names,
    })
}

/// Open and parse an ISO image, choosing the best directory tree:
/// Rock Ridge names first, then Joliet, then plain ISO 9660.
fn parse_iso(path: &Path) -> Result<IsoImage> {
    let mut file = File::open(path)?;
    let file_len = file.metadata()?.len();
    let (primary, joliet, udf) = scan_volume_descriptors(&mut file, file_len)?;

    let primary_tree = match &primary {
        Some(vd) => Some(walk_tree(&mut file, file_len, vd)),
        None => None,
    };
    let (mut tree, method) = match primary_tree {
        Some(Ok(tree)) if tree.used_rock_ridge_names => (tree, "Rock Ridge"),
        primary_result => {
            // No Rock Ridge names (or the primary tree is broken):
            // prefer Joliet when present, fall back to primary.
            let joliet_tree = match &joliet {
                Some(vd) => Some(walk_tree(&mut file, file_len, vd)),
                None => None,
            };
            match (joliet_tree, primary_result) {
                (Some(Ok(tree)), _) => (tree, "Joliet"),
                (_, Some(Ok(tree))) => (tree, "ISO9660"),
                (Some(Err(e)), _) => return Err(e),
                (_, Some(Err(e))) => return Err(e),
                (None, None) => {
                    if udf {
                        return Err(EngineError::unsupported(
                            "UDF-only disc images are not supported yet; this image has no ISO 9660/Joliet directory tree to read",
                        ));
                    }
                    return Err(EngineError::corrupt(
                        "iso: no ISO 9660 primary volume descriptor found (not an ISO image, or truncated)",
                    ));
                }
            }
        }
    };

    for entry in &mut tree.entries {
        if entry.symlink {
            // Extracted as an empty file; report that size honestly
            // so progress totals match what is written.
            entry.info.size = 0;
            entry.info.packed_size = 0;
        }
        entry.info.method = if entry.symlink {
            format!("{method} (symlink)")
        } else {
            method.to_string()
        };
    }
    Ok(IsoImage {
        entries: tree.entries,
    })
}

// ---------------------------------------------------------------------------
// Streaming entry reader
// ---------------------------------------------------------------------------

/// Reads one entry's extents in order, seeking between them. A short
/// image surfaces as an `UnexpectedEof` read error instead of a
/// silently truncated file.
struct IsoEntryReader {
    file: File,
    extents: Vec<Extent>,
    index: usize,
    pos_in_extent: u64,
    seeked: bool,
}

impl IsoEntryReader {
    fn new(path: &Path, extents: Vec<Extent>) -> Result<Self> {
        Ok(IsoEntryReader {
            file: File::open(path)?,
            extents,
            index: 0,
            pos_in_extent: 0,
            seeked: false,
        })
    }
}

impl Read for IsoEntryReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            let Some(extent) = self.extents.get(self.index) else {
                return Ok(0);
            };
            let remaining = extent.len.saturating_sub(self.pos_in_extent);
            if remaining == 0 {
                self.index += 1;
                self.pos_in_extent = 0;
                self.seeked = false;
                continue;
            }
            if !self.seeked {
                self.file
                    .seek(SeekFrom::Start(extent.offset + self.pos_in_extent))?;
                self.seeked = true;
            }
            let to_read = remaining.min(buf.len() as u64) as usize;
            let n = self.file.read(&mut buf[..to_read])?;
            if n == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "iso: file data extends past the end of the image (truncated ISO?)",
                ));
            }
            self.pos_in_extent += n as u64;
            return Ok(n);
        }
    }
}

/// Reader that fails on first read; used so unsupported entries
/// (interleaved extents) flow through the normal per-entry failure
/// path in `ExtractCtx`, including partial-file cleanup.
struct FailReader(String);

impl Read for FailReader {
    fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::new(io::ErrorKind::Unsupported, self.0.clone()))
    }
}

fn entry_reader(path: &Path, entry: &IsoEntry) -> Result<Box<dyn Read>> {
    if entry.interleaved {
        return Ok(Box::new(FailReader(
            "iso: interleaved (XA) file extents are not supported".to_string(),
        )));
    }
    if entry.symlink {
        // Never materialize a link; extract as an empty file.
        return Ok(Box::new(io::empty()));
    }
    Ok(Box::new(IsoEntryReader::new(path, entry.extents.clone())?))
}

// ---------------------------------------------------------------------------
// Backend operations (same shapes as tar_ops)
// ---------------------------------------------------------------------------

pub fn list_iso(path: &Path) -> Result<ArchiveInfo> {
    Ok(parse_iso(path)?.info())
}

pub fn extract_iso(
    path: &Path,
    opts: &ExtractOptions,
    progress: &mut ProgressCb,
    conflict: &mut ConflictCb,
) -> Result<ExtractReport> {
    let image = parse_iso(path)?;
    let info = image.info();
    std::fs::create_dir_all(&opts.dest)?;
    let mut ctx = ExtractCtx::new(&info, opts, path);
    for entry in &image.entries {
        if !ctx.is_selected(&entry.info.path) {
            continue;
        }
        if ctx.is_resume_done(&entry.info.path) {
            ctx.note_skipped();
            continue;
        }
        if entry.info.is_dir {
            let empty: &[u8] = &[];
            ctx.extract_bytes(&entry.info, empty, progress, conflict)?;
            continue;
        }
        let mut reader = entry_reader(path, entry)?;
        ctx.extract_stream(&entry.info, &mut reader, progress, conflict)?;
    }
    if opts.delete_source_after && ctx.report.failed.is_empty() && !ctx.report.stopped_early {
        if std::fs::remove_file(path).is_ok() {
            ctx.report.source_deleted = true;
        }
    }
    Ok(ctx.report)
}

pub fn test_iso(path: &Path) -> Result<TestReport> {
    let image = parse_iso(path)?;
    let mut report = TestReport {
        ok: true,
        entries_tested: 0,
        failures: Vec::new(),
    };
    let mut buf = vec![0u8; 256 * 1024];
    for entry in &image.entries {
        report.entries_tested += 1;
        if entry.info.is_dir {
            continue;
        }
        let result = (|| -> Result<u64> {
            let mut reader = entry_reader(path, entry)?;
            let mut total = 0u64;
            loop {
                let n = reader.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                total += n as u64;
            }
            Ok(total)
        })();
        match result {
            Ok(total) if total == entry.info.size || entry.symlink => {}
            Ok(total) => {
                report.ok = false;
                report.failures.push((
                    entry.info.path.clone(),
                    format!(
                        "iso: expected {} bytes but read {total}",
                        entry.info.size
                    ),
                ));
            }
            Err(e) => {
                report.ok = false;
                report.failures.push((entry.info.path.clone(), e.to_string()));
            }
        }
    }
    Ok(report)
}

fn find_entry<'a>(image: &'a IsoImage, entry_name: &str) -> Result<&'a IsoEntry> {
    let target = normalize_entry_name(entry_name);
    image
        .entries
        .iter()
        .find(|e| e.info.path == target)
        .ok_or_else(|| EngineError::EntryNotFound(entry_name.to_string()))
}

pub fn read_entry_iso(path: &Path, entry_name: &str, max_bytes: u64) -> Result<Vec<u8>> {
    let image = parse_iso(path)?;
    let entry = find_entry(&image, entry_name)?;
    if entry.info.is_dir {
        return Err(EngineError::invalid(format!("{entry_name} is a directory")));
    }
    let mut reader = entry_reader(path, entry)?;
    let mut out = Vec::new();
    reader
        .by_ref()
        .take(max_bytes)
        .read_to_end(&mut out)
        .map_err(EngineError::Io)?;
    Ok(out)
}

/// Stream one entry to a temp file (drag-out / nested archive /
/// preview of large ISO files) without loading it into memory.
pub fn extract_entry_to_temp_iso(path: &Path, entry_name: &str) -> Result<PathBuf> {
    let image = parse_iso(path)?;
    let entry = find_entry(&image, entry_name)?;
    if entry.info.is_dir {
        return Err(EngineError::invalid(format!("{entry_name} is a directory")));
    }
    let dir = crate::util::make_temp_dir("entry")?;
    let rel = sanitize_entry_path(&entry.info.path)
        .ok_or_else(|| EngineError::invalid(format!("unsafe entry path: {entry_name}")))?;
    let out = safe_join(&dir, &rel)
        .ok_or_else(|| EngineError::invalid(format!("unsafe entry path: {entry_name}")))?;
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut reader = entry_reader(path, entry)?;
    let mut file = File::create(&out)?;
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = reader.read(&mut buf).map_err(EngineError::Io)?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])?;
    }
    file.flush()?;
    Ok(out)
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn version_suffix_stripping() {
        assert_eq!(strip_version("HELLO.TXT;1"), "HELLO.TXT");
        assert_eq!(strip_version("FILE.;1"), "FILE");
        assert_eq!(strip_version("README;12"), "README");
        assert_eq!(strip_version("no-version.txt"), "no-version.txt");
        assert_eq!(strip_version("semi;colon.txt"), "semi;colon.txt");
    }

    #[test]
    fn component_sanitization() {
        assert_eq!(sanitize_component(".."), "_");
        assert_eq!(sanitize_component("."), "_");
        assert_eq!(sanitize_component("../../evil.txt"), ".._.._evil.txt");
        assert_eq!(sanitize_component("a/b\\c.txt"), "a_b_c.txt");
        assert_eq!(sanitize_component("trailing. "), "trailing");
        assert_eq!(sanitize_component(""), "_");
        assert_eq!(sanitize_component("normal name.txt"), "normal name.txt");
    }

    #[test]
    fn recording_date_with_timezone() {
        // 2024-01-02 03:04:05 at GMT+8 (32 quarter hours).
        let date = [124, 1, 2, 3, 4, 5, 32];
        let expected = civil_to_unix(2024, 1, 2, 3, 4, 5).unwrap() - 8 * 3600;
        assert_eq!(record_date_unix(&date), Some(expected));
        assert_eq!(record_date_unix(&[124, 0, 0, 0, 0, 0, 0]), None);
    }
}
