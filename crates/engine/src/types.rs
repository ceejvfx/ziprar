//! Public data types shared by every engine operation.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// Archive formats the engine can detect and read.
///
/// RAR reading uses UnRAR; RAR creation uses the user's own RARLAB
/// Rar tool (see `rar_create`). Single-file
/// formats (`Gz`, `Bz2`, `Xz`) present as a one-entry archive.
/// `Iso` is a read-only ISO 9660/Joliet disc image (see `iso_ops`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ArchiveFormat {
    Zip,
    SevenZ,
    Rar,
    Tar,
    TarGz,
    TarBz2,
    TarXz,
    Gz,
    Bz2,
    Xz,
    Iso,
    Unknown,
}

impl ArchiveFormat {
    pub fn name(&self) -> &'static str {
        match self {
            ArchiveFormat::Zip => "ZIP",
            ArchiveFormat::SevenZ => "7z",
            ArchiveFormat::Rar => "RAR",
            ArchiveFormat::Tar => "TAR",
            ArchiveFormat::TarGz => "TAR.GZ",
            ArchiveFormat::TarBz2 => "TAR.BZ2",
            ArchiveFormat::TarXz => "TAR.XZ",
            ArchiveFormat::Gz => "GZ",
            ArchiveFormat::Bz2 => "BZ2",
            ArchiveFormat::Xz => "XZ",
            ArchiveFormat::Iso => "ISO",
            ArchiveFormat::Unknown => "Unknown",
        }
    }

    pub fn is_tar_family(&self) -> bool {
        matches!(
            self,
            ArchiveFormat::Tar | ArchiveFormat::TarGz | ArchiveFormat::TarBz2 | ArchiveFormat::TarXz
        )
    }

    pub fn is_single_file(&self) -> bool {
        matches!(self, ArchiveFormat::Gz | ArchiveFormat::Bz2 | ArchiveFormat::Xz)
    }
}

/// One entry inside an archive.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EntryInfo {
    /// Archive-internal path, always with forward slashes.
    pub path: String,
    /// Uncompressed size in bytes (0 for directories).
    pub size: u64,
    /// Compressed size in bytes; 0 when the format does not store a
    /// per-entry packed size (TAR family, RAR, solid 7z entries).
    pub packed_size: u64,
    pub is_dir: bool,
    /// Modification time as Unix seconds, when stored.
    pub modified: Option<i64>,
    /// Compression/encryption method label, e.g. "Deflated", "LZMA2", "Store".
    pub method: String,
    pub encrypted: bool,
    pub crc32: Option<u32>,
}

/// Listing of a whole archive.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchiveInfo {
    pub format: ArchiveFormat,
    pub entries: Vec<EntryInfo>,
    pub comment: Option<String>,
    /// Sum of uncompressed entry sizes.
    pub total_size: u64,
    /// Sum of packed entry sizes (0 entries contribute 0).
    pub total_packed: u64,
}

impl ArchiveInfo {
    pub(crate) fn finish(mut self) -> Self {
        self.total_size = self.entries.iter().map(|e| e.size).sum();
        self.total_packed = self.entries.iter().map(|e| e.packed_size).sum();
        self
    }
}

/// Progress snapshot passed to progress callbacks.
#[derive(Debug, Clone, Default)]
pub struct Progress {
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub current_file: String,
    pub files_done: usize,
    pub files_total: usize,
    pub bytes_per_sec: f64,
}

/// Returned by a progress callback to steer a running operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    Continue,
    Cancel,
}

/// What to do when an extraction target already exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConflictPolicy {
    Replace,
    Skip,
    /// Rename the incoming file to `name (1).ext`, `name (2).ext`, ...
    Rename,
    /// Ask through the conflict callback for every conflict.
    Ask,
}

/// Decision returned by a conflict callback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictDecision {
    Replace,
    Skip,
    Rename,
    ReplaceAll,
    SkipAll,
    RenameAll,
}

/// Progress callback: receives snapshots, returns [`Control`].
/// Used as `&mut ProgressCb<'_>` (i.e. `&mut dyn FnMut(Progress) -> Control`).
pub type ProgressCb<'a> = dyn FnMut(Progress) -> Control + 'a;
/// Conflict callback: receives the existing target path, returns a decision.
pub type ConflictCb<'a> = dyn FnMut(&std::path::Path) -> ConflictDecision + 'a;

/// Resumable extraction state. Persist with [`JobState::save`] and pass back
/// through [`ExtractOptions::resume_from`] to skip finished entries.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobState {
    pub archive: PathBuf,
    pub dest: PathBuf,
    pub done_entries: Vec<String>,
    /// Unix seconds when the job started.
    pub started: i64,
}

impl JobState {
    pub fn new(archive: PathBuf, dest: PathBuf) -> Self {
        JobState {
            archive,
            dest,
            done_entries: Vec::new(),
            started: crate::util::now_unix(),
        }
    }

    /// Default sidecar location: `<dest>/.archiver-job.json`.
    pub fn default_path(dest: &std::path::Path) -> PathBuf {
        dest.join(".archiver-job.json")
    }

    pub fn save(&self, path: &std::path::Path) -> crate::error::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self).unwrap_or_default())?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    pub fn load(path: &std::path::Path) -> crate::error::Result<Self> {
        let text = std::fs::read_to_string(path)?;
        serde_json::from_str(&text)
            .map_err(|e| crate::error::EngineError::invalid(format!("bad job state file: {e}")))
    }

    pub fn is_done(&self, entry: &str) -> bool {
        self.done_entries.iter().any(|e| e == entry)
    }
}

/// Options for [`crate::extract`].
#[derive(Clone)]
pub struct ExtractOptions {
    pub dest: PathBuf,
    /// Entry paths to extract; `None` extracts everything.
    pub selection: Option<Vec<String>>,
    pub password: Option<String>,
    pub conflict: ConflictPolicy,
    /// Avoid double nesting (`dest/root/root/...`): when every entry shares
    /// one top-level folder `D` and the destination folder is already named
    /// `D` (the usual "Extract to <archive stem>" target, where the stem
    /// equals `D`), the common root is flattened one level.
    pub smart_extract: bool,
    /// ZIP-only space-saving extraction: entries are extracted in reverse
    /// order and the archive is truncated after each CRC-verified file, so
    /// disk usage stays close to the extracted data alone. See the module
    /// docs of `zip_ops` for the exact algorithm and safety rules.
    /// For non-ZIP archives the engine falls back to a normal extraction
    /// and sets `low_space_fallback` in the report.
    pub low_space: bool,
    /// With `low_space`, `keep_zip = true` disables truncation entirely
    /// (normal extraction, archive untouched). Default `true`.
    pub keep_zip: bool,
    /// Delete the source archive after a fully successful extraction.
    pub delete_source_after: bool,
    /// Worker threads; 0 = auto. Used where parallel work is safe
    /// (hashing/manifest); entry extraction itself is sequential so that
    /// conflict callbacks and low-space truncation stay deterministic.
    pub threads: usize,
    /// Scan local file headers instead of the central directory (ZIP).
    /// Recovers entries from archives whose central directory is missing
    /// or corrupt, e.g. a low-space-truncated prefix. Also engaged
    /// automatically when a ZIP central directory cannot be read.
    pub rescue: bool,
    /// Skip entries listed as done in this state.
    pub resume_from: Option<JobState>,
    /// When set, the engine rewrites this job-state file after every
    /// finished entry so an interrupted extraction can resume.
    pub job_state_path: Option<PathBuf>,
    /// Shared pause flag: while `true` the engine sleeps in 100 ms loops
    /// (still watching `cancelled`).
    pub paused: Arc<AtomicBool>,
    /// Shared cancel flag, checked alongside the progress callback's
    /// [`Control::Cancel`].
    pub cancelled: Arc<AtomicBool>,
}

impl Default for ExtractOptions {
    fn default() -> Self {
        ExtractOptions {
            dest: PathBuf::new(),
            selection: None,
            password: None,
            conflict: ConflictPolicy::Ask,
            smart_extract: false,
            low_space: false,
            keep_zip: true,
            delete_source_after: false,
            threads: 0,
            rescue: false,
            resume_from: None,
            job_state_path: None,
            paused: Arc::new(AtomicBool::new(false)),
            cancelled: Arc::new(AtomicBool::new(false)),
        }
    }
}

/// Result of an extraction.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExtractReport {
    pub files_extracted: usize,
    pub bytes_written: u64,
    pub skipped: usize,
    /// (entry path, error message) for entries that could not be extracted.
    pub failed: Vec<(String, String)>,
    /// Bytes reclaimed by low-space truncation (0 for normal extraction).
    pub space_saved_bytes: u64,
    /// True when low-space was requested for a non-ZIP archive and a normal
    /// extraction was performed instead.
    pub low_space_fallback: bool,
    /// True when the ZIP local-header rescue scanner was used.
    pub rescue_used: bool,
    /// True when extraction stopped early (low-space failure stop).
    pub stopped_early: bool,
    /// True when the source archive was deleted (`delete_source_after`, or
    /// fully consumed by low-space truncation).
    pub source_deleted: bool,
}

/// Formats the engine can create. RAR creation runs the user's own
/// RARLAB Rar tool (see `rar_create`); ZipRAR ships no RAR
/// compressor because RAR creation is RARLAB-proprietary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CreateFormat {
    Zip,
    SevenZ,
    Rar,
}

/// Options for [`crate::create_archive`].
#[derive(Clone)]
pub struct CreateOptions {
    pub format: CreateFormat,
    /// 0 = store (no compression), 1..=9 = compression level.
    pub level: u8,
    /// ZIP: AES-256 per entry. 7z: AES-256 content + encrypted header.
    pub password: Option<String>,
    /// Split the finished archive into raw volumes `out.001`, `out.002`, ...
    /// of at most this many bytes. Reassembly is plain concatenation (the
    /// same `.001` scheme 7-Zip uses); the engine reads such sets back
    /// transparently when given the `.001` file (or the base path).
    pub split_size: Option<u64>,
    /// ZIP archive comment (ignored for 7z, which has no comment support).
    pub comment: Option<String>,
    /// Reopen and fully test the archive after writing it.
    pub verify_after: bool,
    /// Write `<out>.sha256.json` listing the SHA-256 of every source file.
    pub manifest_sidecar: bool,
    /// RAR only: path to the user's Rar tool (`rar.exe` / `rar`).
    /// `None` auto-detects (WinRAR install folders, then `PATH`).
    pub rar_tool: Option<PathBuf>,
    /// RAR only: solid archive (`-s`).
    pub solid: bool,
    /// RAR only: add a 3% recovery record (`-rr3p`).
    pub recovery_record: bool,
    /// RAR only: with a password, also encrypt file headers/names
    /// (`-hp` instead of `-p`). Default `true`.
    pub encrypt_headers: bool,
    pub threads: usize,
    pub paused: Arc<AtomicBool>,
    pub cancelled: Arc<AtomicBool>,
}

impl Default for CreateOptions {
    fn default() -> Self {
        CreateOptions {
            format: CreateFormat::Zip,
            level: 6,
            password: None,
            split_size: None,
            comment: None,
            verify_after: false,
            manifest_sidecar: false,
            rar_tool: None,
            solid: false,
            recovery_record: false,
            encrypt_headers: true,
            threads: 0,
            paused: Arc::new(AtomicBool::new(false)),
            cancelled: Arc::new(AtomicBool::new(false)),
        }
    }
}

/// Result of archive creation.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreateReport {
    pub files_added: usize,
    pub bytes_in: u64,
    /// Total archive bytes written (sum of volumes when split).
    pub bytes_out: u64,
    /// Volume paths when split; empty otherwise.
    pub volumes: Vec<PathBuf>,
    pub verified: bool,
    pub manifest_path: Option<PathBuf>,
}

/// Result of [`crate::test_archive`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TestReport {
    pub ok: bool,
    pub entries_tested: usize,
    pub failures: Vec<(String, String)>,
}

/// Result of [`crate::repair_zip`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RepairReport {
    pub entries_recovered: usize,
    pub entries_failed: Vec<String>,
    pub bytes_recovered: u64,
}

/// Checksum algorithms supported by the checksum helpers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChecksumAlgo {
    Sha256,
    Md5,
}

/// One hit from [`crate::search_in_archives`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHit {
    pub archive: PathBuf,
    pub entry: String,
}

/// Result of [`crate::benchmark`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BenchmarkReport {
    /// Deflate compression throughput, MiB/s.
    pub compress_mbps: f64,
    /// Deflate decompression throughput, MiB/s.
    pub decompress_mbps: f64,
    /// LZMA2 (7z) compression throughput, MiB/s, when measured.
    pub lzma2_compress_mbps: Option<f64>,
    /// LZMA2 (7z) decompression throughput, MiB/s, when measured.
    pub lzma2_decompress_mbps: Option<f64>,
}

/// Output format for [`crate::export_file_list`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListFormat {
    Csv,
    Text,
}
