//! TAR family backend (plain TAR, TAR.GZ/BZ2/XZ) and single-file
//! GZ/BZ2/XZ streams presented as one-entry archives.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use crate::common::ExtractCtx;
use crate::error::{EngineError, Result};
use crate::types::{
    ArchiveFormat, ArchiveInfo, ConflictCb, EntryInfo, ExtractOptions, ExtractReport,
    ProgressCb, TestReport,
};
use crate::util::{archive_stem, normalize_entry_name};

fn open_tar_reader(path: &Path, format: ArchiveFormat) -> Result<Box<dyn Read>> {
    let file = File::open(path)?;
    let reader: Box<dyn Read> = match format {
        ArchiveFormat::Tar => Box::new(file),
        ArchiveFormat::TarGz => Box::new(flate2::read::GzDecoder::new(file)),
        ArchiveFormat::TarBz2 => Box::new(bzip2::read::BzDecoder::new(file)),
        ArchiveFormat::TarXz => Box::new(xz2::read::XzDecoder::new(file)),
        _ => return Err(EngineError::unsupported(format!("{} is not a TAR format", format.name()))),
    };
    Ok(reader)
}

fn method_label(format: ArchiveFormat) -> &'static str {
    match format {
        ArchiveFormat::Tar => "Store",
        ArchiveFormat::TarGz => "GZIP",
        ArchiveFormat::TarBz2 => "BZIP2",
        ArchiveFormat::TarXz => "XZ",
        ArchiveFormat::Gz => "GZIP",
        ArchiveFormat::Bz2 => "BZIP2",
        ArchiveFormat::Xz => "XZ",
        _ => "Store",
    }
}

pub fn list_tar(path: &Path, format: ArchiveFormat) -> Result<ArchiveInfo> {
    let reader = open_tar_reader(path, format)?;
    let mut archive = tar::Archive::new(reader);
    let mut entries = Vec::new();
    let iter = archive
        .entries()
        .map_err(|e| EngineError::corrupt(format!("tar: {e}")))?;
    for entry in iter {
        let entry = entry.map_err(|e| EngineError::corrupt(format!("tar: {e}")))?;
        let header = entry.header();
        let raw_path = entry
            .path()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        let is_dir = header.entry_type().is_dir();
        entries.push(EntryInfo {
            path: normalize_entry_name(&raw_path),
            size: header.size().unwrap_or(0),
            packed_size: if format == ArchiveFormat::Tar {
                header.size().unwrap_or(0)
            } else {
                0
            },
            is_dir,
            modified: header.mtime().ok().map(|t| t as i64),
            method: method_label(format).to_string(),
            encrypted: false,
            crc32: None,
        });
    }
    Ok(ArchiveInfo {
        format,
        entries,
        comment: None,
        total_size: 0,
        total_packed: 0,
    }
    .finish())
}

pub fn extract_tar(
    path: &Path,
    format: ArchiveFormat,
    opts: &ExtractOptions,
    progress: &mut ProgressCb,
    conflict: &mut ConflictCb,
) -> Result<ExtractReport> {
    let info = list_tar(path, format)?;
    std::fs::create_dir_all(&opts.dest)?;
    let mut ctx = ExtractCtx::new(&info, opts, path);

    // TAR is sequential: reopen and walk entries in order, matching the
    // listing by index.
    let reader = open_tar_reader(path, format)?;
    let mut archive = tar::Archive::new(reader);
    let iter = archive
        .entries()
        .map_err(|e| EngineError::corrupt(format!("tar: {e}")))?;
    let mut index = 0usize;
    for entry in iter {
        let mut entry = entry.map_err(|e| EngineError::corrupt(format!("tar: {e}")))?;
        let entry_info = &info.entries[index.min(info.entries.len().saturating_sub(1))];
        index += 1;
        if !ctx.is_selected(&entry_info.path) {
            continue;
        }
        if ctx.is_resume_done(&entry_info.path) {
            ctx.note_skipped();
            continue;
        }
        if entry_info.is_dir {
            let empty: &[u8] = &[];
            ctx.extract_bytes(entry_info, empty, progress, conflict)?;
            continue;
        }
        ctx.extract_stream(entry_info, &mut entry, progress, conflict)?;
    }

    if opts.delete_source_after && ctx.report.failed.is_empty() && !ctx.report.stopped_early {
        if std::fs::remove_file(path).is_ok() {
            ctx.report.source_deleted = true;
        }
    }
    Ok(ctx.report)
}

pub fn test_tar(path: &Path, format: ArchiveFormat) -> Result<TestReport> {
    let info = list_tar(path, format)?;
    let reader = open_tar_reader(path, format)?;
    let mut archive = tar::Archive::new(reader);
    let iter = archive
        .entries()
        .map_err(|e| EngineError::corrupt(format!("tar: {e}")))?;
    let mut report = TestReport {
        ok: true,
        entries_tested: 0,
        failures: Vec::new(),
    };
    let mut index = 0usize;
    let mut buf = vec![0u8; 256 * 1024];
    for entry in iter {
        let mut entry = match entry {
            Ok(e) => e,
            Err(e) => {
                report.ok = false;
                report.failures.push((format!("entry {index}"), e.to_string()));
                break;
            }
        };
        let entry_info = &info.entries[index.min(info.entries.len().saturating_sub(1))];
        index += 1;
        report.entries_tested += 1;
        if entry_info.is_dir {
            continue;
        }
        loop {
            match entry.read(&mut buf) {
                Ok(0) => break,
                Ok(_) => {}
                Err(e) => {
                    report.ok = false;
                    report.failures.push((entry_info.path.clone(), e.to_string()));
                    break;
                }
            }
        }
    }
    Ok(report)
}

pub fn read_entry_tar(
    path: &Path,
    format: ArchiveFormat,
    entry_name: &str,
    max_bytes: u64,
) -> Result<Vec<u8>> {
    let target = normalize_entry_name(entry_name);
    let reader = open_tar_reader(path, format)?;
    let mut archive = tar::Archive::new(reader);
    let iter = archive
        .entries()
        .map_err(|e| EngineError::corrupt(format!("tar: {e}")))?;
    for entry in iter {
        let mut entry = entry.map_err(|e| EngineError::corrupt(format!("tar: {e}")))?;
        let raw_path = entry
            .path()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        if normalize_entry_name(&raw_path) == target {
            if entry.header().entry_type().is_dir() {
                return Err(EngineError::invalid(format!("{entry_name} is a directory")));
            }
            let mut out = Vec::new();
            entry
                .by_ref()
                .take(max_bytes)
                .read_to_end(&mut out)
                .map_err(EngineError::Io)?;
            return Ok(out);
        }
    }
    Err(EngineError::EntryNotFound(entry_name.to_string()))
}

// ---------------------------------------------------------------------------
// Single-file GZ / BZ2 / XZ
// ---------------------------------------------------------------------------

fn single_entry_name(path: &Path, format: ArchiveFormat) -> String {
    // Prefer the name stored in a gzip header when present.
    if format == ArchiveFormat::Gz {
        if let Ok(file) = File::open(path) {
            let dec = flate2::read::GzDecoder::new(file);
            if let Some(header) = dec.header() {
                if let Some(name) = header.filename() {
                    let s = String::from_utf8_lossy(name).to_string();
                    if !s.is_empty() {
                        return normalize_entry_name(&s);
                    }
                }
            }
        }
    }
    archive_stem(path)
}

fn open_single_reader(path: &Path, format: ArchiveFormat) -> Result<Box<dyn Read>> {
    let file = File::open(path)?;
    let reader: Box<dyn Read> = match format {
        ArchiveFormat::Gz => Box::new(flate2::read::GzDecoder::new(file)),
        ArchiveFormat::Bz2 => Box::new(bzip2::read::BzDecoder::new(file)),
        ArchiveFormat::Xz => Box::new(xz2::read::XzDecoder::new(file)),
        _ => return Err(EngineError::unsupported("not a single-file format")),
    };
    Ok(reader)
}

pub fn list_single(path: &Path, format: ArchiveFormat) -> Result<ArchiveInfo> {
    let packed = std::fs::metadata(path)?.len();
    // Decompressed size requires a full pass for these formats.
    let mut reader = open_single_reader(path, format)?;
    let mut size = 0u64;
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => size += n as u64,
            Err(e) => return Err(EngineError::corrupt(format!("{} stream: {e}", format.name()))),
        }
    }
    let modified = if format == ArchiveFormat::Gz {
        File::open(path).ok().and_then(|f| {
            flate2::read::GzDecoder::new(f)
                .header()
                .map(|h| h.mtime() as i64)
                .filter(|t| *t > 0)
        })
    } else {
        None
    };
    Ok(ArchiveInfo {
        format,
        entries: vec![EntryInfo {
            path: single_entry_name(path, format),
            size,
            packed_size: packed,
            is_dir: false,
            modified,
            method: method_label(format).to_string(),
            encrypted: false,
            crc32: None,
        }],
        comment: None,
        total_size: 0,
        total_packed: 0,
    }
    .finish())
}

pub fn extract_single(
    path: &Path,
    format: ArchiveFormat,
    opts: &ExtractOptions,
    progress: &mut ProgressCb,
    conflict: &mut ConflictCb,
) -> Result<ExtractReport> {
    let info = list_single(path, format)?;
    std::fs::create_dir_all(&opts.dest)?;
    let mut ctx = ExtractCtx::new(&info, opts, path);
    let entry = &info.entries[0];
    if ctx.is_selected(&entry.path) && !ctx.is_resume_done(&entry.path) {
        let mut reader = open_single_reader(path, format)?;
        ctx.extract_stream(entry, &mut reader, progress, conflict)?;
    } else if ctx.is_resume_done(&entry.path) {
        ctx.note_skipped();
    }
    if opts.delete_source_after && ctx.report.failed.is_empty() && !ctx.report.stopped_early {
        if std::fs::remove_file(path).is_ok() {
            ctx.report.source_deleted = true;
        }
    }
    Ok(ctx.report)
}

pub fn test_single(path: &Path, format: ArchiveFormat) -> Result<TestReport> {
    let info = list_single(path, format)?;
    Ok(TestReport {
        ok: true,
        entries_tested: info.entries.len(),
        failures: Vec::new(),
    })
}

pub fn read_entry_single(
    path: &Path,
    format: ArchiveFormat,
    entry_name: &str,
    max_bytes: u64,
) -> Result<Vec<u8>> {
    let name = single_entry_name(path, format);
    if normalize_entry_name(entry_name) != name {
        return Err(EngineError::EntryNotFound(entry_name.to_string()));
    }
    let mut reader = open_single_reader(path, format)?;
    let mut out = Vec::new();
    reader
        .by_ref()
        .take(max_bytes)
        .read_to_end(&mut out)
        .map_err(|e| EngineError::corrupt(format!("{} stream: {e}", format.name())))?;
    let _ = io::sink();
    Ok(out)
}
