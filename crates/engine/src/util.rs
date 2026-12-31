//! Shared helpers: path sanitization (zip-slip protection), conflict
//! resolution, progress plumbing, hashing and time conversion.

use std::collections::HashSet;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

use crate::error::{EngineError, Result};
use crate::types::{ConflictCb, ConflictDecision, ConflictPolicy, Control, Progress, ProgressCb};

pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Days-from-civil (Howard Hinnant's algorithm) -> Unix seconds.
pub fn civil_to_unix(year: i64, month: u32, day: u32, hour: u32, min: u32, sec: u32) -> Option<i64> {
    if !(1..=12).contains(&month) || day == 0 || day > 31 || hour > 23 || min > 59 || sec > 60 {
        return None;
    }
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = ((month + 9) % 12) as i64;
    let doy = (153 * mp + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(days * 86400 + hour as i64 * 3600 + min as i64 * 60 + sec as i64)
}

/// Unix seconds -> (year, month, day, hour, minute, second) in UTC.
pub fn unix_to_civil(secs: i64) -> (i64, u32, u32, u32, u32, u32) {
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (hour, min, sec) = ((rem / 3600) as u32, ((rem % 3600) / 60) as u32, (rem % 60) as u32);
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = if month <= 2 { y + 1 } else { y };
    (year, month, day, hour, min, sec)
}

/// Convert a DOS date/time pair (ZIP local timestamps) to Unix seconds.
pub fn dos_to_unix(date: u16, time: u16) -> Option<i64> {
    if date == 0 {
        return None;
    }
    let day = (date & 0x1F) as u32;
    let month = ((date >> 5) & 0x0F) as u32;
    let year = ((date >> 9) as i64) + 1980;
    let sec = ((time & 0x1F) as u32) * 2;
    let min = ((time >> 5) & 0x3F) as u32;
    let hour = ((time >> 11) & 0x1F) as u32;
    civil_to_unix(year, month, day, hour, min, sec)
}

/// Convert Unix seconds to a DOS date/time pair; clamps to the DOS range.
pub fn unix_to_dos(secs: i64) -> (u16, u16) {
    let (year, month, day, hour, min, sec) = unix_to_civil(secs);
    let year = year.clamp(1980, 2107);
    let date = (((year - 1980) as u16) << 9) | ((month as u16) << 5) | (day as u16);
    let time = ((hour as u16) << 11) | ((min as u16) << 5) | ((sec / 2) as u16);
    (date, time)
}

pub fn system_time_to_unix(t: SystemTime) -> Option<i64> {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => Some(d.as_secs() as i64),
        Err(e) => Some(-(e.duration().as_secs() as i64)),
    }
}

#[allow(deprecated)]
pub fn set_mtime(path: &Path, unix_secs: Option<i64>) {
    if let Some(secs) = unix_secs {
        let ft = filetime::FileTime::from_unix_time(secs, 0);
        let _ = filetime::set_file_times(path, ft, ft);
    }
}

/// Sanitize an archive-internal entry path for safe extraction under a
/// destination directory (zip-slip protection).
///
/// Rules:
/// - Backslashes are treated as separators.
/// - Absolute paths lose their root (`/etc/passwd` -> `etc/passwd`).
/// - Windows drive prefixes (`C:`) and UNC prefixes are stripped.
/// - `.` components are dropped; `..` components are dropped too, so the
///   result can never escape the destination (`../evil.txt` -> `evil.txt`,
///   `a/../../b` -> `b`).
/// - Returns `None` when nothing usable remains (e.g. the entry is just
///   `../` or `/`); such entries must be skipped, never written.
pub fn sanitize_entry_path(name: &str) -> Option<PathBuf> {
    let unified = name.replace('\\', "/");
    // Resolve components with a stack: ".." pops the previous component
    // when there is one and is dropped at the root, so the result is the
    // path the entry *would* name inside the destination and can never
    // climb above it (`a/../../b` -> `b`, `a/b/../c` -> `a/c`).
    let mut stack: Vec<&str> = Vec::new();
    for part in unified.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            stack.pop();
            continue;
        }
        // Strip a drive prefix like "C:" (also handles "C:file" leftovers).
        let part = if part.len() >= 2 && part.as_bytes()[1] == b':' && part.as_bytes()[0].is_ascii_alphabetic() {
            &part[2..]
        } else {
            part
        };
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            stack.pop();
            continue;
        }
        stack.push(part);
    }
    if stack.is_empty() {
        None
    } else {
        Some(stack.iter().collect())
    }
}

/// Join `rel` under `dest`, guaranteeing the result stays inside `dest`.
/// `rel` must already be sanitized; this is a belt-and-braces check.
pub fn safe_join(dest: &Path, rel: &Path) -> Option<PathBuf> {
    let mut out = dest.to_path_buf();
    for comp in rel.components() {
        match comp {
            Component::Normal(c) => out.push(c),
            _ => return None,
        }
    }
    Some(out)
}

/// Normalize an entry path for display/comparison: forward slashes, no
/// leading `./`, no trailing slash for files (dirs keep no trailing slash
/// either; `is_dir` carries that information).
pub fn normalize_entry_name(name: &str) -> String {
    let mut s = name.replace('\\', "/");
    while let Some(rest) = s.strip_prefix("./") {
        s = rest.to_string();
    }
    while s.starts_with('/') {
        s.remove(0);
    }
    while s.ends_with('/') && s.len() > 1 {
        s.pop();
    }
    s
}

/// Archive file stem used by smart-extract: strips known archive extensions
/// including double ones (`photos.tar.gz` -> `photos`, `x.zip.001` -> `x`).
pub fn archive_stem(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let lower = name.to_lowercase();
    for ext in [
        ".tar.gz", ".tar.bz2", ".tar.xz", ".tgz", ".tbz2", ".txz", ".zip", ".7z", ".rar", ".tar",
        ".gz", ".bz2", ".xz", ".jar", ".cbz", ".iso",
    ] {
        if lower.ends_with(ext) {
            return name[..name.len() - ext.len()].to_string();
        }
    }
    // Split volume: name.001 -> stem of the base name.
    if let Some(idx) = lower.rfind(".001") {
        if idx + 4 == lower.len() {
            return archive_stem(Path::new(&name[..idx]));
        }
    }
    Path::new(&name)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or(name)
}

/// Compute the smart-extract root to flatten, if any.
///
/// Returns `Some(root)` when every (selected) entry lives under one shared
/// top-level folder `root` AND flattening avoids a double nest: the
/// destination folder is already named `root` (the standard auto-chosen
/// "Extract to <stem>" target, where `<stem> == root`), or `root` equals
/// the archive stem and the destination folder is named after the stem.
/// In that case entries are written with `root/` stripped, so the result is
/// `dest/file` instead of `dest/root/file` inside an already-named folder.
pub fn smart_flatten_root(entry_paths: &[String], dest: &Path, archive_path: &Path) -> Option<String> {
    let mut root: Option<String> = None;
    for p in entry_paths {
        let first = p.split('/').next().unwrap_or("");
        if first.is_empty() {
            return None;
        }
        // A top-level *file* (no slash) means there is no single root folder.
        if !p.contains('/') {
            return None;
        }
        match &root {
            None => root = Some(first.to_string()),
            Some(r) if r == first => {}
            Some(_) => return None,
        }
    }
    let root = root?;
    let dest_name = dest.file_name().map(|n| n.to_string_lossy().to_string());
    let stem = archive_stem(archive_path);
    let dest_is_root = dest_name.as_deref() == Some(root.as_str());
    let dest_is_stem_root = root == stem && dest_name.as_deref() == Some(stem.as_str());
    if dest_is_root || dest_is_stem_root {
        Some(root)
    } else {
        None
    }
}

/// Strip the flatten root from a sanitized relative path.
pub fn strip_root(rel: &Path, root: &str) -> PathBuf {
    let mut comps = rel.components();
    if let Some(Component::Normal(first)) = comps.next() {
        if first == root {
            let rest: PathBuf = comps.collect();
            return rest;
        }
    }
    rel.to_path_buf()
}

/// Tracks "apply to all" conflict decisions during one extraction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedConflict {
    Write(PathBuf),
    Skip,
}

pub struct ConflictResolver {
    policy: ConflictPolicy,
    sticky: Option<ConflictPolicy>,
}

impl ConflictResolver {
    pub fn new(policy: ConflictPolicy) -> Self {
        ConflictResolver { policy, sticky: None }
    }

    pub fn resolve(&mut self, target: &Path, cb: &mut ConflictCb) -> ResolvedConflict {
        if !target.exists() {
            return ResolvedConflict::Write(target.to_path_buf());
        }
        let policy = self.sticky.unwrap_or(self.policy);
        match policy {
            ConflictPolicy::Replace => ResolvedConflict::Write(target.to_path_buf()),
            ConflictPolicy::Skip => ResolvedConflict::Skip,
            ConflictPolicy::Rename => ResolvedConflict::Write(renamed_path(target)),
            ConflictPolicy::Ask => match cb(target) {
                ConflictDecision::Replace => ResolvedConflict::Write(target.to_path_buf()),
                ConflictDecision::Skip => ResolvedConflict::Skip,
                ConflictDecision::Rename => ResolvedConflict::Write(renamed_path(target)),
                ConflictDecision::ReplaceAll => {
                    self.sticky = Some(ConflictPolicy::Replace);
                    ResolvedConflict::Write(target.to_path_buf())
                }
                ConflictDecision::SkipAll => {
                    self.sticky = Some(ConflictPolicy::Skip);
                    ResolvedConflict::Skip
                }
                ConflictDecision::RenameAll => {
                    self.sticky = Some(ConflictPolicy::Rename);
                    ResolvedConflict::Write(renamed_path(target))
                }
            },
        }
    }
}

/// `dir/name.ext` -> `dir/name (1).ext` (first free number).
pub fn renamed_path(target: &Path) -> PathBuf {
    let parent = target.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let stem = target
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let ext = target.extension().map(|e| e.to_string_lossy().to_string());
    for n in 1..u32::MAX {
        let name = match &ext {
            Some(e) => format!("{stem} ({n}).{e}"),
            None => format!("{stem} ({n})"),
        };
        let candidate = parent.join(name);
        if !candidate.exists() {
            return candidate;
        }
    }
    target.to_path_buf()
}

/// Progress reporting with pause/cancel plumbing.
pub struct ProgressTracker {
    pub total_bytes: u64,
    pub files_total: usize,
    pub done_bytes: u64,
    pub files_done: usize,
    pub current_file: String,
    started: Instant,
    paused: std::sync::Arc<AtomicBool>,
    cancelled: std::sync::Arc<AtomicBool>,
}

impl ProgressTracker {
    pub fn new(
        total_bytes: u64,
        files_total: usize,
        paused: std::sync::Arc<AtomicBool>,
        cancelled: std::sync::Arc<AtomicBool>,
    ) -> Self {
        ProgressTracker {
            total_bytes,
            files_total,
            done_bytes: 0,
            files_done: 0,
            current_file: String::new(),
            started: Instant::now(),
            paused,
            cancelled,
        }
    }

    fn snapshot(&self) -> Progress {
        let elapsed = self.started.elapsed().as_secs_f64();
        Progress {
            done_bytes: self.done_bytes,
            total_bytes: self.total_bytes,
            current_file: self.current_file.clone(),
            files_done: self.files_done,
            files_total: self.files_total,
            bytes_per_sec: if elapsed > 0.0 {
                self.done_bytes as f64 / elapsed
            } else {
                0.0
            },
        }
    }

    /// Wait while paused (100 ms loops, watching the cancel flag), then
    /// invoke the callback. Returns `Err(Cancelled)` when cancelled.
    pub fn checkpoint(&self, cb: &mut ProgressCb) -> Result<()> {
        while self.paused.load(Ordering::SeqCst) {
            if self.cancelled.load(Ordering::SeqCst) {
                return Err(EngineError::Cancelled);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if self.cancelled.load(Ordering::SeqCst) {
            return Err(EngineError::Cancelled);
        }
        match cb(self.snapshot()) {
            Control::Continue => Ok(()),
            Control::Cancel => Err(EngineError::Cancelled),
        }
    }

    /// Invoke the callback without waiting on the pause flag. Used by
    /// external-tool operations (RAR creation) that cannot pause.
    pub fn emit(&self, cb: &mut ProgressCb) -> Result<()> {
        if self.cancelled.load(Ordering::SeqCst) {
            return Err(EngineError::Cancelled);
        }
        match cb(self.snapshot()) {
            Control::Continue => Ok(()),
            Control::Cancel => Err(EngineError::Cancelled),
        }
    }

    pub fn set_current(&mut self, name: &str) {
        self.current_file = name.to_string();
    }

    pub fn add_bytes(&mut self, n: u64) {
        self.done_bytes += n;
    }

    pub fn file_done(&mut self) {
        self.files_done += 1;
    }
}

/// Copy from `reader` to `writer` in chunks, updating progress and honoring
/// pause/cancel. Returns bytes copied. The reader is consumed to EOF, which
/// is what triggers CRC verification in the zip/7z decoders.
pub fn copy_with_progress<R: Read, W: io::Write>(
    reader: &mut R,
    writer: &mut W,
    tracker: &mut ProgressTracker,
    cb: &mut ProgressCb,
) -> Result<u64> {
    let mut buf = vec![0u8; 256 * 1024];
    let mut total = 0u64;
    loop {
        tracker.checkpoint(cb)?;
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n])?;
        total += n as u64;
        tracker.add_bytes(n as u64);
    }
    writer.flush()?;
    Ok(total)
}

/// Read a reader fully (discarding output) with progress checkpoints; used
/// for archive testing where CRC verification happens at EOF.
pub fn drain_with_progress<R: Read>(
    reader: &mut R,
    tracker: &mut ProgressTracker,
    cb: &mut ProgressCb,
) -> Result<u64> {
    let mut sink = io::sink();
    copy_with_progress(reader, &mut sink, tracker, cb)
}

/// SHA-256 hex of a file, streamed.
pub fn sha256_file(path: &Path) -> Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 128 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex_lower(&hasher.finalize()))
}

pub fn sha256_bytes(data: &[u8]) -> String {
    hex_lower(&Sha256::digest(data))
}

pub fn hex_lower(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// Collect (source file, archive name) pairs for the given source paths.
/// Directories contribute their own name as the archive root
/// (`docs/a.txt` for source dir `docs`), files contribute their file name.
/// Pairs are sorted by archive name for deterministic archives.
pub fn collect_sources(sources: &[PathBuf]) -> Result<Vec<(PathBuf, String)>> {
    let mut pairs: Vec<(PathBuf, String)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for src in sources {
        let meta = std::fs::metadata(src)
            .map_err(|e| EngineError::invalid(format!("source {}: {e}", src.display())))?;
        if meta.is_file() {
            let name = src
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .ok_or_else(|| EngineError::invalid(format!("bad source path {}", src.display())))?;
            if seen.insert(name.clone()) {
                pairs.push((src.clone(), name));
            }
        } else if meta.is_dir() {
            let root_name = src
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let parent = src.parent().map(|p| p.to_path_buf()).unwrap_or_default();
            for entry in walkdir::WalkDir::new(src).follow_links(false) {
                let entry = entry.map_err(|e| EngineError::other(format!("walk: {e}")))?;
                let path = entry.path().to_path_buf();
                let rel = path.strip_prefix(&parent).unwrap_or(&path);
                let arc_name = path_to_archive_name(rel);
                if entry.file_type().is_dir() {
                    // Record directories explicitly (including empty ones),
                    // except the source root itself which is implied.
                    if path != *src && seen.insert(arc_name.clone()) {
                        pairs.push((path, arc_name));
                    } else if path == *src {
                        let _ = root_name;
                    }
                } else if entry.file_type().is_file() && seen.insert(arc_name.clone()) {
                    pairs.push((path, arc_name));
                }
            }
            // Make sure the root dir itself is present when empty.
            if pairs.iter().all(|(_, n)| !n.starts_with(&format!("{root_name}/"))) {
                let any_file = walkdir::WalkDir::new(src)
                    .into_iter()
                    .filter_map(|e| e.ok())
                    .any(|e| e.file_type().is_file());
                if !any_file && seen.insert(root_name.clone()) {
                    pairs.push((src.clone(), root_name));
                }
            }
        }
    }
    pairs.sort_by(|a, b| a.1.cmp(&b.1));
    Ok(pairs)
}

pub fn path_to_archive_name(rel: &Path) -> String {
    rel.components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().to_string()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Create a unique temp directory under the system temp dir.
pub fn make_temp_dir(tag: &str) -> Result<PathBuf> {
    let base = std::env::temp_dir();
    for i in 0..1000u32 {
        let dir = base.join(format!("archiver-{tag}-{}-{i}", std::process::id()));
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(EngineError::Io(e)),
        }
    }
    Err(EngineError::other("could not create temp directory"))
}
