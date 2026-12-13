//! RAR backend (extract / test / list only) built on the `unrar` crate,
//! which wraps RARLAB's UnRAR library. RAR creation is proprietary and
//! intentionally not offered.
//!
//! The UnRAR API is sequential (no random access): entries are processed
//! front to back. Reading an entry fully verifies its CRC. RAR4 archives
//! store no password-check value, so a wrong RAR4 password surfaces as a
//! CRC failure and is reported as `WrongPassword` when a password was
//! supplied.

use std::path::Path;

use unrar::Archive as RarArchive;

use crate::common::ExtractCtx;
use crate::error::{map_rar_err, EngineError, Result};
use crate::types::{
    ArchiveFormat, ArchiveInfo, ConflictCb, EntryInfo, ExtractOptions, ExtractReport,
    ProgressCb, TestReport,
};
use crate::util::{dos_to_unix, normalize_entry_name};

fn open_archive<'a>(
    path: &'a Path,
    password: Option<&'a str>,
) -> RarArchive<'a> {
    match password {
        Some(pw) => RarArchive::with_password(path, pw.as_bytes()),
        None => RarArchive::new(path),
    }
}

fn header_to_entry(header: &unrar::FileHeader) -> EntryInfo {
    let name = header.filename.to_string_lossy().to_string();
    let method = if header.method == 0x30 {
        "Store".to_string()
    } else {
        format!("RAR ({:#x})", header.method)
    };
    EntryInfo {
        path: normalize_entry_name(&name),
        size: header.unpacked_size,
        // The UnRAR header API does not expose per-entry packed sizes.
        packed_size: 0,
        is_dir: header.is_directory(),
        modified: {
            let t = header.file_time;
            if t == 0 {
                None
            } else {
                dos_to_unix((t >> 16) as u16, (t & 0xFFFF) as u16)
            }
        },
        method,
        encrypted: header.is_encrypted(),
        crc32: Some(header.file_crc),
    }
}

pub fn list_rar(path: &Path, password: Option<&str>) -> Result<ArchiveInfo> {
    let archive = open_archive(path, password)
        .open_for_listing()
        .map_err(|e| map_rar_err(e, password.is_some()))?;
    let mut entries = Vec::new();
    let mut current = archive;
    loop {
        match current.read_header() {
            Ok(Some(header)) => {
                entries.push(header_to_entry(header.entry()));
                current = header.skip().map_err(|e| map_rar_err(e, password.is_some()))?;
            }
            Ok(None) => break,
            Err(e) => return Err(map_rar_err(e, password.is_some())),
        }
    }
    Ok(ArchiveInfo {
        format: ArchiveFormat::Rar,
        entries,
        comment: None,
        total_size: 0,
        total_packed: 0,
    }
    .finish())
}

pub fn extract_rar(
    path: &Path,
    opts: &ExtractOptions,
    progress: &mut ProgressCb,
    conflict: &mut ConflictCb,
) -> Result<ExtractReport> {
    let info = list_rar(path, opts.password.as_deref())?;
    std::fs::create_dir_all(&opts.dest)?;
    let mut ctx = ExtractCtx::new(&info, opts, path);

    let mut current = open_archive(path, opts.password.as_deref())
        .open_for_processing()
        .map_err(|e| map_rar_err(e, opts.password.is_some()))?;
    loop {
        let header = match current.read_header() {
            Ok(Some(h)) => h,
            Ok(None) => break,
            Err(e) => return Err(map_rar_err(e, opts.password.is_some())),
        };
        let entry = header_to_entry(header.entry());
        if !ctx.is_selected(&entry.path) {
            current = header.skip().map_err(|e| map_rar_err(e, opts.password.is_some()))?;
            continue;
        }
        if ctx.is_resume_done(&entry.path) {
            ctx.note_skipped();
            current = header.skip().map_err(|e| map_rar_err(e, opts.password.is_some()))?;
            continue;
        }
        if entry.encrypted && opts.password.is_none() {
            return Err(EngineError::PasswordRequired);
        }
        if entry.is_dir {
            let empty: &[u8] = &[];
            ctx.extract_bytes(&entry, empty, progress, conflict)?;
            current = header.skip().map_err(|e| map_rar_err(e, opts.password.is_some()))?;
            continue;
        }
        match header.read() {
            Ok((bytes, rest)) => {
                ctx.extract_bytes(&entry, &bytes, progress, conflict)?;
                current = rest;
            }
            Err(e) => return Err(map_rar_err(e, opts.password.is_some())),
        }
    }

    if opts.delete_source_after && ctx.report.failed.is_empty() && !ctx.report.stopped_early {
        if std::fs::remove_file(path).is_ok() {
            ctx.report.source_deleted = true;
        }
    }
    Ok(ctx.report)
}

pub fn test_rar(path: &Path, password: Option<&str>) -> Result<TestReport> {
    let info = list_rar(path, password)?;
    let mut report = TestReport {
        ok: true,
        entries_tested: 0,
        failures: Vec::new(),
    };
    let mut current = open_archive(path, password)
        .open_for_processing()
        .map_err(|e| map_rar_err(e, password.is_some()))?;
    let mut index = 0usize;
    loop {
        let header = match current.read_header() {
            Ok(Some(h)) => h,
            Ok(None) => break,
            Err(e) => return Err(map_rar_err(e, password.is_some())),
        };
        let entry = &info.entries[index.min(info.entries.len().saturating_sub(1))];
        index += 1;
        report.entries_tested += 1;
        if entry.is_dir {
            current = header.skip().map_err(|e| map_rar_err(e, password.is_some()))?;
            continue;
        }
        if entry.encrypted && password.is_none() {
            return Err(EngineError::PasswordRequired);
        }
        match header.test() {
            Ok(rest) => current = rest,
            Err(e) => {
                let mapped = map_rar_err(e, password.is_some());
                match mapped {
                    EngineError::WrongPassword | EngineError::PasswordRequired => return Err(mapped),
                    other => {
                        report.ok = false;
                        report.failures.push((entry.path.clone(), other.to_string()));
                        // UnRAR cannot continue past a failed entry reliably.
                        break;
                    }
                }
            }
        }
    }
    Ok(report)
}

pub fn read_entry_rar(
    path: &Path,
    entry_name: &str,
    password: Option<&str>,
    max_bytes: u64,
) -> Result<Vec<u8>> {
    let target = normalize_entry_name(entry_name);
    let mut current = open_archive(path, password)
        .open_for_processing()
        .map_err(|e| map_rar_err(e, password.is_some()))?;
    loop {
        let header = match current.read_header() {
            Ok(Some(h)) => h,
            Ok(None) => break,
            Err(e) => return Err(map_rar_err(e, password.is_some())),
        };
        let entry = header_to_entry(header.entry());
        if entry.path == target {
            if entry.is_dir {
                return Err(EngineError::invalid(format!("{entry_name} is a directory")));
            }
            if entry.encrypted && password.is_none() {
                return Err(EngineError::PasswordRequired);
            }
            let (mut bytes, _rest) = header
                .read()
                .map_err(|e| map_rar_err(e, password.is_some()))?;
            bytes.truncate(max_bytes as usize);
            return Ok(bytes);
        }
        current = header.skip().map_err(|e| map_rar_err(e, password.is_some()))?;
    }
    Err(EngineError::EntryNotFound(entry_name.to_string()))
}
