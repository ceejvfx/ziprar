//! # archiver-engine
//!
//! The archive engine for **ZipRAR by CJVFX** (Tauri, Windows + Linux).
//!
//! Supported formats: ZIP (create/extract/test, AES-256 passwords,
//! comments, split volumes, low-space truncation extraction, rescue and
//! repair), 7z (create/extract/test, LZMA2, AES-256 passwords), RAR
//! (extract/test/list via UnRAR; creation via the user's own RARLAB
//! Rar tool — see `rar_create`), TAR and
//! TAR.GZ/BZ2/XZ (extract/test/list), single-file GZ/BZ2/XZ, and
//! ISO 9660/Joliet disc images with basic Rock Ridge names
//! (read-only extract/test/list; UDF-only images are reported as
//! unsupported).
//!
//! Safety properties:
//! - Every extracted entry path is sanitized (zip-slip protection):
//!   absolute paths, drive letters and `..` traversal can never write
//!   outside the destination.
//! - Low-space ZIP extraction truncates the archive only after an entry
//!   has been written and CRC-verified, and stops without truncating on
//!   any failure (see `zip_ops` module docs).
//! - Entry deletion rebuilds and tests the archive before replacing the
//!   original.
//! - Duplicate scanning follows the exact rule "same name/variant AND
//!   same content (SHA-256)" and is report-only: there is no delete
//!   function for duplicates in this crate.
//!
//! Password failures are distinguishable: [`EngineError::PasswordRequired`]
//! vs [`EngineError::WrongPassword`].

pub mod checksum;
pub mod common;
pub mod detect;
pub mod dupe;
pub mod error;
pub mod gamepack;
pub mod iso_ops;
pub mod misc;
pub mod ops;
pub mod rar_create;
pub mod rar_ops;
pub mod sevenz_ops;
pub mod tar_ops;
pub mod types;
pub mod util;
pub mod zip_ops;

pub use checksum::{checksum_file, verify_checksum_file};
pub use detect::detect_format;
pub use dupe::{
    dupe_scan, DupeFile, DupeGroup, DupeReport, SameContentDifferentName,
    SameNameDifferentContent, SimilarPair,
};
pub use error::{EngineError, Result};
pub use gamepack::{
    game_pack_create, game_pack_manifest, game_pack_restore, GamePackFile, GamePackManifest,
    GamePackRestoreReport,
};
pub use misc::{benchmark, export_file_list, search_in_archives};
pub use ops::{
    convert_archive, create_archive, delete_entries, extract, extract_entry_to_temp, get_comment,
    list_archive, read_entry_bytes, repair_zip, set_comment, test_archive,
};
pub use rar_create::{find_rar_tool, latest_rar_x64_installer_name, rar_tool_info, RarToolInfo};
pub use types::{
    ArchiveFormat, ArchiveInfo, BenchmarkReport, ChecksumAlgo, ConflictCb, ConflictDecision,
    ConflictPolicy, Control, CreateFormat, CreateOptions, CreateReport, EntryInfo,
    ExtractOptions, ExtractReport, JobState, ListFormat, Progress, ProgressCb, RepairReport,
    SearchHit, TestReport,
};
