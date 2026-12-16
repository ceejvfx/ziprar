//! 7z backend built on `sevenz-rust` 0.6 (pure Rust, LZMA2 + AES-256).
//!
//! Notes on the library, verified against its source:
//! - Password encryption IS supported (feature `aes256`): content is
//!   encrypted with AES-256-SHA256 and the header can be encrypted too.
//! - Archives have no comment field in this library, so comments are
//!   reported as unsupported.
//! - Reading is folder-based: `for_each_entries` decodes solid folders
//!   sequentially and verifies per-entry CRC32 while reading.
//! - Writing via `push_archive_entry` stores each file in its own folder
//!   (non-solid), which keeps single-entry reads cheap.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use sevenz_rust::lzma::LZMA2Options;
use sevenz_rust::{
    AesEncoderOptions, Archive, MethodOptions, Password, SevenZArchiveEntry, SevenZMethod,
    SevenZMethodConfiguration, SevenZReader, SevenZWriter,
};

use crate::common::ExtractCtx;
use crate::error::{map_7z_err, EngineError, Result};
use crate::types::{
    ArchiveFormat, ArchiveInfo, ConflictCb, CreateOptions, EntryInfo, ExtractOptions,
    ExtractReport, ProgressCb, TestReport,
};
use crate::util::{normalize_entry_name, ProgressTracker};

const AES_METHOD_ID: &[u8] = &[0x06, 0xF1, 0x07, 0x01];

fn password_of(pw: Option<&str>) -> Password {
    match pw {
        Some(p) => Password::from(p),
        None => Password::empty(),
    }
}

/// (method label, encrypted) for the folder an entry belongs to.
fn entry_method(archive: &Archive, file_index: usize) -> (String, bool) {
    let folder_idx = archive
        .stream_map
        .file_folder_index
        .get(file_index)
        .copied()
        .flatten();
    if let Some(fi) = folder_idx {
        if let Some(folder) = archive.folders.get(fi) {
            let mut names: Vec<String> = Vec::new();
            let mut encrypted = false;
            for coder in &folder.coders {
                let id = coder.decompression_method_id();
                if id == AES_METHOD_ID {
                    encrypted = true;
                    names.push("AES-256".to_string());
                } else if let Some(m) = SevenZMethod::by_id(id) {
                    names.push(m.name().to_string());
                } else {
                    names.push("Unknown".to_string());
                }
            }
            if !names.is_empty() {
                return (names.join("+"), encrypted);
            }
        }
    }
    ("LZMA2".to_string(), false)
}

fn filetime_to_unix(raw: u64) -> Option<i64> {
    if raw == 0 {
        return None;
    }
    // Windows FILETIME: 100 ns ticks since 1601-01-01.
    Some((raw / 10_000_000) as i64 - 11_644_473_600)
}

fn archive_info_from(archive: &Archive) -> ArchiveInfo {
    let mut entries = Vec::with_capacity(archive.files.len());
    for (i, f) in archive.files.iter().enumerate() {
        let (method, encrypted) = entry_method(archive, i);
        entries.push(EntryInfo {
            path: normalize_entry_name(&f.name),
            size: f.size,
            packed_size: f.compressed_size,
            is_dir: f.is_directory,
            modified: if f.has_last_modified_date {
                filetime_to_unix(f.last_modified_date.to_raw())
            } else {
                None
            },
            method,
            encrypted,
            crc32: if f.has_crc { Some(f.crc as u32) } else { None },
        });
    }
    ArchiveInfo {
        format: ArchiveFormat::SevenZ,
        entries,
        comment: None,
        total_size: 0,
        total_packed: 0,
    }
    .finish()
}

pub fn list_7z(path: &Path, password: Option<&str>) -> Result<ArchiveInfo> {
    let reader = SevenZReader::open(path, password_of(password))
        .map_err(|e| map_7z_err(e, password.is_some()))?;
    Ok(archive_info_from(reader.archive()))
}

fn entry_info_for(archive: &Archive, index: usize, f: &SevenZArchiveEntry) -> EntryInfo {
    let (method, encrypted) = entry_method(archive, index);
    EntryInfo {
        path: normalize_entry_name(&f.name),
        size: f.size,
        packed_size: f.compressed_size,
        is_dir: f.is_directory,
        modified: if f.has_last_modified_date {
            filetime_to_unix(f.last_modified_date.to_raw())
        } else {
            None
        },
        method,
        encrypted,
        crc32: if f.has_crc { Some(f.crc as u32) } else { None },
    }
}

pub fn extract_7z(
    path: &Path,
    opts: &ExtractOptions,
    progress: &mut ProgressCb,
    conflict: &mut ConflictCb,
) -> Result<ExtractReport> {
    let info = list_7z(path, opts.password.as_deref())?;
    std::fs::create_dir_all(&opts.dest)?;
    let mut reader = SevenZReader::open(path, password_of(opts.password.as_deref()))
        .map_err(|e| map_7z_err(e, opts.password.is_some()))?;
    let archive_snapshot = reader.archive().clone();
    let mut ctx = ExtractCtx::new(&info, opts, path);

    // The 7z reader decodes sequentially; entries are matched to the
    // listing by index so selection/resume/smart rules line up.
    let mut index = 0usize;
    let mut fatal: Option<EngineError> = None;
    let result = reader.for_each_entries(|entry, entry_reader| {
        let my_index = index;
        index += 1;
        if fatal.is_some() {
            return Ok(false);
        }
        let entry_info = entry_info_for(&archive_snapshot, my_index, entry);
        let outcome = if !ctx.is_selected(&entry_info.path) {
            Ok(true)
        } else if ctx.is_resume_done(&entry_info.path) {
            ctx.note_skipped();
            Ok(true)
        } else {
            match ctx.extract_stream(&entry_info, entry_reader, progress, conflict) {
                Ok(_) => Ok(true),
                Err(e) => {
                    fatal = Some(e);
                    Ok(false)
                }
            }
        };
        // Solid folders decode sequentially: any unread remainder of this
        // entry (selection skip, conflict skip, partial failure) must be
        // drained or the next entry's data would be misaligned. Drain
        // errors on skipped/failed entries are ignored on purpose.
        let mut sink = std::io::sink();
        let _ = std::io::copy(entry_reader, &mut sink);
        outcome
    });
    if let Some(e) = fatal {
        return Err(e);
    }
    result.map_err(|e| map_7z_err(e, opts.password.is_some()))?;

    if opts.delete_source_after && ctx.report.failed.is_empty() && !ctx.report.stopped_early {
        if std::fs::remove_file(path).is_ok() {
            ctx.report.source_deleted = true;
        }
    }
    Ok(ctx.report)
}

/// Reader wrapper that feeds the progress tracker while the 7z writer
/// pulls file contents, and honors pause/cancel flags.
struct ProgressReader<R: Read> {
    inner: R,
    tracker: *mut ProgressTracker,
    paused: std::sync::Arc<std::sync::atomic::AtomicBool>,
    cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

// The pointer is only used on the calling thread during push_archive_entry.
unsafe impl<R: Read> Send for ProgressReader<R> {}

impl<R: Read> Read for ProgressReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        while self.paused.load(std::sync::atomic::Ordering::SeqCst) {
            if self.cancelled.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "cancelled"));
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        if self.cancelled.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "cancelled"));
        }
        let n = self.inner.read(buf)?;
        if n > 0 {
            unsafe {
                (*self.tracker).add_bytes(n as u64);
            }
        }
        Ok(n)
    }
}

fn lzma2_options_for_level(level: u8) -> LZMA2Options {
    let dict_size: u32 = match level {
        0 | 1 => 1 << 16,
        2 => 1 << 18,
        3 => 1 << 20,
        4 => 1 << 21,
        5 => 1 << 22,
        6 => 1 << 23,
        7 => 1 << 24,
        8 => 1 << 25,
        _ => 1 << 26,
    };
    LZMA2Options {
        dict_size,
        ..Default::default()
    }
}

/// Write a 7z archive. Returns (files_added, bytes_in).
pub fn write_7z(
    pairs: &[(PathBuf, String)],
    extra_entries: &[(String, Vec<u8>)],
    out: &Path,
    opts: &CreateOptions,
    tracker: &mut ProgressTracker,
    progress: &mut ProgressCb,
) -> Result<(usize, u64)> {
    let mut writer = SevenZWriter::create(out).map_err(|e| map_7z_err(e, false))?;
    let mut methods: Vec<SevenZMethodConfiguration> = Vec::new();
    if let Some(pw) = &opts.password {
        methods.push(AesEncoderOptions::new(Password::from(pw.as_str())).into());
    }
    if opts.level == 0 {
        methods.push(SevenZMethod::COPY.into());
    } else {
        methods.push(
            SevenZMethodConfiguration::new(SevenZMethod::LZMA2)
                .with_options(MethodOptions::LZMA2(lzma2_options_for_level(opts.level))),
        );
    }
    writer.set_content_methods(methods);
    writer.set_encrypt_header(opts.password.is_some());

    let mut files_added = 0usize;
    let mut bytes_in = 0u64;
    for (src, arc_name) in pairs {
        tracker.set_current(arc_name);
        tracker.checkpoint(progress)?;
        let entry = SevenZArchiveEntry::from_path(src, arc_name.clone());
        let meta = std::fs::metadata(src)?;
        if meta.is_dir() {
            writer
                .push_archive_entry::<&[u8]>(entry, None)
                .map_err(|e| map_7z_err(e, false))?;
            continue;
        }
        let file = File::open(src)?;
        let reader = ProgressReader {
            inner: file,
            tracker: tracker as *mut ProgressTracker,
            paused: opts.paused.clone(),
            cancelled: opts.cancelled.clone(),
        };
        writer
            .push_archive_entry(entry, Some(reader))
            .map_err(|e| {
                if opts.cancelled.load(std::sync::atomic::Ordering::SeqCst) {
                    EngineError::Cancelled
                } else {
                    map_7z_err(e, false)
                }
            })?;
        bytes_in += meta.len();
        files_added += 1;
        tracker.file_done();
    }
    for (name, bytes) in extra_entries {
        tracker.set_current(name);
        tracker.checkpoint(progress)?;
        let mut entry = SevenZArchiveEntry::new();
        entry.name = name.clone();
        entry.has_stream = true;
        entry.size = bytes.len() as u64;
        writer
            .push_archive_entry(entry, Some(&bytes[..]))
            .map_err(|e| map_7z_err(e, false))?;
        bytes_in += bytes.len() as u64;
        tracker.add_bytes(bytes.len() as u64);
        files_added += 1;
        tracker.file_done();
    }
    writer.finish().map_err(EngineError::Io)?;
    Ok((files_added, bytes_in))
}

pub fn test_7z(path: &Path, password: Option<&str>) -> Result<TestReport> {
    let info = list_7z(path, password)?;
    let mut reader = SevenZReader::open(path, password_of(password))
        .map_err(|e| map_7z_err(e, password.is_some()))?;
    let mut report = TestReport {
        ok: true,
        entries_tested: 0,
        failures: Vec::new(),
    };
    let mut buf = vec![0u8; 256 * 1024];
    let mut index = 0usize;
    let result = reader.for_each_entries(|entry, entry_reader| {
        let entry_info = &info.entries[index.min(info.entries.len().saturating_sub(1))];
        index += 1;
        report.entries_tested += 1;
        if entry.is_directory {
            return Ok(true);
        }
        loop {
            match entry_reader.read(&mut buf) {
                Ok(0) => break,
                Ok(_) => {}
                Err(e) => {
                    report.ok = false;
                    report
                        .failures
                        .push((entry_info.path.clone(), e.to_string()));
                    break;
                }
            }
        }
        Ok(true)
    });
    result.map_err(|e| map_7z_err(e, password.is_some()))?;
    Ok(report)
}

pub fn read_entry_7z(
    path: &Path,
    entry_name: &str,
    password: Option<&str>,
    max_bytes: u64,
) -> Result<Vec<u8>> {
    let info = list_7z(path, password)?;
    let target = normalize_entry_name(entry_name);
    let entry_info = info
        .entries
        .iter()
        .find(|e| e.path == target)
        .ok_or_else(|| EngineError::EntryNotFound(entry_name.to_string()))?;
    if entry_info.is_dir {
        return Err(EngineError::invalid(format!("{entry_name} is a directory")));
    }
    let mut reader = SevenZReader::open(path, password_of(password))
        .map_err(|e| map_7z_err(e, password.is_some()))?;
    let mut found: Option<Vec<u8>> = None;
    let result = reader.for_each_entries(|entry, entry_reader| {
        if normalize_entry_name(&entry.name) == target {
            let mut out = Vec::new();
            let mut limited = entry_reader.take(max_bytes);
            match limited.read_to_end(&mut out) {
                Ok(_) => {
                    found = Some(out);
                    return Ok(false);
                }
                Err(e) => return Err(sevenz_rust::Error::io(e)),
            }
        }
        // Drain skipped entries so solid-folder decoding stays aligned.
        let mut sink = std::io::sink();
        let _ = std::io::copy(entry_reader, &mut sink);
        Ok(true)
    });
    result.map_err(|e| map_7z_err(e, password.is_some()))?;
    found.ok_or_else(|| EngineError::EntryNotFound(entry_name.to_string()))
}

/// Rebuild the 7z archive without `entries_to_delete`, test the rebuild,
/// then replace the original.
pub fn delete_entries_7z(path: &Path, entries_to_delete: &[String], password: Option<&str>) -> Result<()> {
    let info = list_7z(path, password)?;
    let delete_set: std::collections::HashSet<String> =
        entries_to_delete.iter().map(|s| normalize_entry_name(s)).collect();
    let keep: Vec<&EntryInfo> = info
        .entries
        .iter()
        .filter(|e| !delete_set.contains(&e.path))
        .collect();

    let dir = path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let tmp_path = dir.join(format!(
        ".archiver-rebuild-{}-{}.7z.tmp",
        std::process::id(),
        crate::util::now_unix()
    ));

    let rebuild = (|| -> Result<()> {
        // Stage kept files in a temp dir so write_7z can stream them.
        let stage = crate::util::make_temp_dir("7z-delete")?;
        let stage_result = (|| -> Result<()> {
            let mut pairs: Vec<(PathBuf, String)> = Vec::new();
            for entry in &keep {
                if entry.is_dir {
                    let d = stage.join(&entry.path);
                    std::fs::create_dir_all(&d)?;
                    pairs.push((d, entry.path.clone()));
                } else {
                    let bytes = read_entry_7z(path, &entry.path, password, u64::MAX)?;
                    let f = stage.join(&entry.path);
                    if let Some(parent) = f.parent() {
                        std::fs::create_dir_all(parent)?;
                    }
                    std::fs::write(&f, &bytes)?;
                    pairs.push((f, entry.path.clone()));
                }
            }
            let mut create_opts = CreateOptions {
                format: crate::types::CreateFormat::SevenZ,
                level: 6,
                password: password.map(|s| s.to_string()),
                ..Default::default()
            };
            create_opts.comment = None;
            let total: u64 = keep.iter().map(|e| e.size).sum();
            let mut tracker = ProgressTracker::new(
                total,
                keep.len(),
                create_opts.paused.clone(),
                create_opts.cancelled.clone(),
            );
            let mut noop = |_p: crate::types::Progress| crate::types::Control::Continue;
            write_7z(&pairs, &[], &tmp_path, &create_opts, &mut tracker, &mut noop)?;
            Ok(())
        })();
        let _ = std::fs::remove_dir_all(&stage);
        stage_result
    })();

    if let Err(e) = rebuild {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e);
    }
    let test = test_7z(&tmp_path, password)?;
    if !test.ok {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(EngineError::corrupt(
            "rebuilt 7z archive failed verification; original untouched",
        ));
    }
    std::fs::rename(&tmp_path, path)?;
    Ok(())
}
