//! ZIP backend: list / extract / create / test, comments, entry deletion,
//! plus the two ZIP-specific features:
//!
//! * **Low-space extraction** (the Hatch method): entries are extracted in
//!   reverse central-directory order (descending local-header offset).
//!   After an entry has been fully written *and* CRC-verified by reading
//!   it to EOF, the archive file is truncated to that entry's local-header
//!   offset. Everything after the cut (the entry just extracted, later
//!   entries already extracted, and the central directory) is gone, but
//!   all metadata was read into memory first and every not-yet-extracted
//!   entry lives before the cut, so extraction can continue. On any
//!   failure (CRC mismatch, I/O error) extraction stops immediately and
//!   nothing further is truncated; the remaining prefix stays readable by
//!   the rescue scanner below. Truncation only ever happens for a suffix
//!   of entries that were all extracted successfully: if an entry is
//!   skipped (selection filter or conflict-skip), no truncation is done
//!   at or below its offset, so its data is preserved. This mode works on
//!   the original archive file by design — that is the point — but it
//!   never truncates past unverified data. `keep_zip = true` disables
//!   truncation entirely.
//!
//! * **Rescue / repair**: when the central directory is missing or
//!   corrupt (including a low-space prefix), local file headers are
//!   scanned directly. Stored, Deflate and Bzip2 entries are recovered
//!   and CRC-checked; AES-encrypted entries cannot be rescued without
//!   the central directory and are reported as failures.

use std::fs::File;
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};

use zip::write::SimpleFileOptions;
use zip::{AesMode, CompressionMethod, ZipArchive, ZipWriter};

use crate::common::{EntryOutcome, ExtractCtx};
use crate::error::{map_zip_err, map_zip_io_err, EngineError, Result};
use crate::types::{
    ArchiveFormat, ArchiveInfo, ConflictCb, CreateOptions, EntryInfo, ExtractOptions,
    ExtractReport, ProgressCb, RepairReport, TestReport,
};
use crate::util::{
    civil_to_unix, normalize_entry_name, unix_to_dos, ProgressTracker,
};

// ---------------------------------------------------------------------------
// Listing
// ---------------------------------------------------------------------------

fn zip_entry_info<R: Read + Seek>(f: &zip::read::ZipFile<'_, R>) -> EntryInfo {
    let modified = f.last_modified().and_then(|dt| {
        civil_to_unix(
            dt.year() as i64,
            dt.month() as u32,
            dt.day() as u32,
            dt.hour() as u32,
            dt.minute() as u32,
            dt.second() as u32,
        )
    });
    let crc = f.crc32();
    let encrypted = f.encrypted();
    EntryInfo {
        path: normalize_entry_name(f.name()),
        size: f.size(),
        packed_size: f.compressed_size(),
        is_dir: f.is_dir(),
        modified,
        method: f.compression().to_string(),
        encrypted,
        // AE-2 stores 0 in the CRC field; report None instead of a fake 0.
        crc32: if encrypted && crc == 0 && f.size() > 0 {
            None
        } else {
            Some(crc)
        },
    }
}

pub fn list_zip(path: &Path) -> Result<ArchiveInfo> {
    let file = File::open(path)?;
    let mut archive = ZipArchive::new(file).map_err(|e| map_zip_err(e, false, false))?;
    let comment = {
        let raw = archive.comment();
        if raw.is_empty() {
            None
        } else {
            Some(String::from_utf8_lossy(raw).to_string())
        }
    };
    let mut entries = Vec::with_capacity(archive.len());
    for i in 0..archive.len() {
        // Raw access lists encrypted entries without needing a password.
        let f = archive
            .by_index_raw(i)
            .map_err(|e| map_zip_err(e, false, false))?;
        entries.push(zip_entry_info(&f));
    }
    Ok(ArchiveInfo {
        format: ArchiveFormat::Zip,
        entries,
        comment,
        total_size: 0,
        total_packed: 0,
    }
    .finish())
}

// ---------------------------------------------------------------------------
// Extraction (normal + low-space + rescue dispatch)
// ---------------------------------------------------------------------------

pub fn extract_zip(
    path: &Path,
    opts: &ExtractOptions,
    progress: &mut ProgressCb,
    conflict: &mut ConflictCb,
) -> Result<ExtractReport> {
    if opts.rescue {
        return extract_zip_rescue(path, opts, progress, conflict);
    }
    let info = match list_zip(path) {
        Ok(info) => info,
        Err(EngineError::Corrupt(_)) => {
            // Central directory unreadable: fall back to the rescue scan.
            return extract_zip_rescue(path, opts, progress, conflict);
        }
        Err(e) => return Err(e),
    };
    std::fs::create_dir_all(&opts.dest)?;
    if opts.low_space && !opts.keep_zip {
        return extract_zip_low_space(path, &info, opts, progress, conflict);
    }
    extract_zip_normal(path, &info, opts, progress, conflict)
}

fn open_zip_entry<'a, R: Read + Seek>(
    archive: &'a mut ZipArchive<R>,
    index: usize,
    password: &Option<String>,
    encrypted: bool,
) -> Result<zip::read::ZipFile<'a, R>> {
    match password {
        Some(pw) => archive
            .by_index_decrypt(index, pw.as_bytes())
            .map_err(|e| map_zip_err(e, encrypted, true)),
        None => archive
            .by_index(index)
            .map_err(|e| map_zip_err(e, encrypted, false)),
    }
}

fn extract_zip_normal(
    path: &Path,
    info: &ArchiveInfo,
    opts: &ExtractOptions,
    progress: &mut ProgressCb,
    conflict: &mut ConflictCb,
) -> Result<ExtractReport> {
    let file = File::open(path)?;
    let mut archive = ZipArchive::new(file).map_err(|e| map_zip_err(e, false, false))?;
    let mut ctx = ExtractCtx::new(info, opts, path);

    for (index, entry) in info.entries.iter().enumerate() {
        if !ctx.is_selected(&entry.path) {
            continue;
        }
        if ctx.is_resume_done(&entry.path) {
            ctx.note_skipped();
            continue;
        }
        if entry.encrypted && opts.password.is_none() {
            return Err(EngineError::PasswordRequired);
        }
        let mut zf = open_zip_entry(&mut archive, index, &opts.password, entry.encrypted)?;
        ctx.extract_stream(entry, &mut zf, progress, conflict)?;
    }

    finish_extract(path, opts, &mut ctx.report);
    Ok(ctx.report)
}

fn finish_extract(path: &Path, opts: &ExtractOptions, report: &mut ExtractReport) {
    if opts.delete_source_after && report.failed.is_empty() && !report.stopped_early {
        if std::fs::remove_file(path).is_ok() {
            report.source_deleted = true;
        }
    }
}

// ---------------------------------------------------------------------------
// Low-space extraction
// ---------------------------------------------------------------------------

fn extract_zip_low_space(
    path: &Path,
    info: &ArchiveInfo,
    opts: &ExtractOptions,
    progress: &mut ProgressCb,
    conflict: &mut ConflictCb,
) -> Result<ExtractReport> {
    // Metadata (incl. local-header offsets) is captured up front; after the
    // first truncation the central directory no longer exists on disk.
    let file = File::open(path)?;
    let mut archive = ZipArchive::new(file).map_err(|e| map_zip_err(e, false, false))?;
    let archive_offset = archive.offset();
    let mut offsets: Vec<u64> = Vec::with_capacity(info.entries.len());
    for i in 0..info.entries.len() {
        let f = archive
            .by_index_raw(i)
            .map_err(|e| map_zip_err(e, false, false))?;
        offsets.push(f.header_start());
    }
    let original_len = std::fs::metadata(path)?.len();

    // Fail fast on a missing password before touching the archive file.
    if opts.password.is_none() && info.entries.iter().any(|e| e.encrypted) {
        return Err(EngineError::PasswordRequired);
    }

    let mut order: Vec<usize> = (0..info.entries.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(offsets[i]));

    let mut ctx = ExtractCtx::new(info, opts, path);
    let trunc_file = std::fs::OpenOptions::new().write(true).open(path)?;
    let mut current_len = original_len;
    // Truncation is only safe for a suffix of successfully extracted
    // entries. The first skipped entry disables truncation at/below it.
    let mut suffix_ok = true;
    let mut all_extracted = true;

    for &index in &order {
        let entry = &info.entries[index];
        if !ctx.is_selected(&entry.path) {
            suffix_ok = false;
            all_extracted = false;
            continue;
        }
        if ctx.is_resume_done(&entry.path) {
            // Already on disk from a previous run: its archive bytes are
            // no longer needed, so truncation may pass it.
            ctx.note_skipped();
            if suffix_ok {
                truncate_to(&trunc_file, offsets[index], &mut current_len, &mut ctx.report)?;
            }
            continue;
        }
        let mut zf = match open_zip_entry(&mut archive, index, &opts.password, entry.encrypted) {
            Ok(zf) => zf,
            Err(e) => {
                // Password failures abort before any truncation of this
                // entry; earlier truncations only removed verified data.
                return Err(e);
            }
        };
        match ctx.extract_stream(entry, &mut zf, progress, conflict)? {
            EntryOutcome::Extracted(_) => {
                if suffix_ok {
                    truncate_to(&trunc_file, offsets[index], &mut current_len, &mut ctx.report)?;
                }
            }
            EntryOutcome::Skipped => {
                suffix_ok = false;
                all_extracted = false;
            }
            EntryOutcome::Failed => {
                // Stop immediately; do not truncate further. The prefix
                // left on disk is rescue-readable.
                ctx.report.stopped_early = true;
                all_extracted = false;
                break;
            }
        }
    }
    drop(trunc_file);
    drop(archive);

    if all_extracted && ctx.report.failed.is_empty() {
        // Everything is extracted: the archive has been fully consumed.
        if suffix_ok && current_len > archive_offset {
            // Should not happen (last truncation lands on the first
            // header), but keep the accounting honest.
            ctx.report.space_saved_bytes += current_len - archive_offset;
        }
        if std::fs::remove_file(path).is_ok() {
            ctx.report.source_deleted = true;
            if archive_offset > 0 {
                ctx.report.space_saved_bytes += archive_offset;
            }
        }
    } else {
        finish_extract(path, opts, &mut ctx.report);
    }
    Ok(ctx.report)
}

fn truncate_to(file: &File, cut: u64, current_len: &mut u64, report: &mut ExtractReport) -> Result<()> {
    if cut < *current_len {
        file.set_len(cut)?;
        report.space_saved_bytes += *current_len - cut;
        *current_len = cut;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Rescue scanner (local file headers) + repair
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct RescueEntry {
    pub name: String,
    pub method: u16,
    pub flags: u16,
    pub crc32: u32,
    pub comp_size: u64,
    pub uncomp_size: u64,
    pub data_offset: usize,
    pub modified: Option<i64>,
    pub encrypted: bool,
    pub is_dir: bool,
}

fn read_u16(data: &[u8], off: usize) -> Option<u16> {
    data.get(off..off + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
}
fn read_u32(data: &[u8], off: usize) -> Option<u32> {
    data.get(off..off + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}
fn read_u64(data: &[u8], off: usize) -> Option<u64> {
    data.get(off..off + 8).map(|b| {
        let mut a = [0u8; 8];
        a.copy_from_slice(b);
        u64::from_le_bytes(a)
    })
}

fn find_signature(data: &[u8], from: usize) -> Option<(usize, [u8; 4])> {
    let mut i = from;
    while i + 4 <= data.len() {
        if data[i] == 0x50 && data[i + 1] == 0x4B {
            let sig = [data[i], data[i + 1], data[i + 2], data[i + 3]];
            if sig == *b"PK\x03\x04" || sig == *b"PK\x01\x02" || sig == *b"PK\x05\x06" || sig == *b"PK\x07\x08" {
                return Some((i, sig));
            }
        }
        i += 1;
    }
    None
}

/// Scan local file headers. Tolerates a junk/SFX prefix and a missing or
/// truncated central directory. Entries whose data runs past EOF are still
/// returned (with their declared sizes); decompression will fail for them
/// and they are reported as failures by the caller.
pub fn scan_local_headers(data: &[u8]) -> Vec<RescueEntry> {
    let mut entries = Vec::new();
    let mut pos = match find_signature(data, 0) {
        Some((p, sig)) if sig == *b"PK\x03\x04" => p,
        _ => return entries,
    };
    loop {
        if pos + 30 > data.len() || &data[pos..pos + 4] != b"PK\x03\x04" {
            break;
        }
        let flags = read_u16(data, pos + 6).unwrap_or(0);
        let method = read_u16(data, pos + 8).unwrap_or(0);
        let mtime = read_u16(data, pos + 10).unwrap_or(0);
        let mdate = read_u16(data, pos + 12).unwrap_or(0);
        let mut crc = read_u32(data, pos + 14).unwrap_or(0);
        let mut comp_size = read_u32(data, pos + 18).unwrap_or(0) as u64;
        let mut uncomp_size = read_u32(data, pos + 22).unwrap_or(0) as u64;
        let name_len = read_u16(data, pos + 26).unwrap_or(0) as usize;
        let extra_len = read_u16(data, pos + 28).unwrap_or(0) as usize;
        let name_start = pos + 30;
        let extra_start = name_start + name_len;
        let data_start = extra_start + extra_len;
        if data_start > data.len() {
            break;
        }
        let name = String::from_utf8_lossy(&data[name_start..name_start + name_len]).to_string();
        // ZIP64 extra field (0x0001) carries real sizes when 0xFFFFFFFF.
        if comp_size == 0xFFFF_FFFF || uncomp_size == 0xFFFF_FFFF {
            let mut epos = extra_start;
            while epos + 4 <= data_start {
                let id = read_u16(data, epos).unwrap_or(0);
                let len = read_u16(data, epos + 2).unwrap_or(0) as usize;
                if id == 0x0001 {
                    let mut p = epos + 4;
                    if uncomp_size == 0xFFFF_FFFF {
                        uncomp_size = read_u64(data, p).unwrap_or(0);
                        p += 8;
                    }
                    if comp_size == 0xFFFF_FFFF {
                        comp_size = read_u64(data, p).unwrap_or(0);
                    }
                }
                epos += 4 + len;
            }
        }

        let has_descriptor = flags & 0x08 != 0;
        let mut next_pos;
        if has_descriptor {
            // Sizes unknown: the data runs to the next signature. A data
            // descriptor (PK\x07\x08 + crc + comp + uncomp) may precede it.
            match find_signature(data, data_start) {
                Some((sig_pos, sig)) => {
                    if sig == *b"PK\x07\x08" {
                        comp_size = (sig_pos - data_start) as u64;
                        crc = read_u32(data, sig_pos + 4).unwrap_or(crc);
                        uncomp_size = read_u32(data, sig_pos + 12).unwrap_or(0) as u64;
                        next_pos = sig_pos + 16;
                        if let Some((p, s)) = find_signature(data, next_pos) {
                            if s == *b"PK\x03\x04" {
                                next_pos = p;
                            }
                        }
                    } else {
                        comp_size = (sig_pos - data_start) as u64;
                        next_pos = sig_pos;
                    }
                }
                None => {
                    comp_size = (data.len() - data_start) as u64;
                    next_pos = data.len();
                }
            }
        } else {
            next_pos = data_start + comp_size as usize;
        }

        let encrypted = flags & 0x01 != 0 || method == 99;
        entries.push(RescueEntry {
            is_dir: name.ends_with('/'),
            name: normalize_entry_name(&name),
            method,
            flags,
            crc32: crc,
            comp_size,
            uncomp_size,
            data_offset: data_start,
            modified: crate::util::dos_to_unix(mdate, mtime),
            encrypted,
        });

        if next_pos >= data.len() {
            break;
        }
        match find_signature(data, next_pos) {
            Some((p, sig)) if sig == *b"PK\x03\x04" => pos = p,
            _ => break,
        }
    }
    entries
}

/// Decompress one rescue entry and verify its CRC.
pub fn rescue_decompress(data: &[u8], entry: &RescueEntry) -> std::result::Result<Vec<u8>, String> {
    if entry.encrypted || entry.method == 99 {
        return Err("encrypted entry cannot be rescued without the central directory".to_string());
    }
    let start = entry.data_offset;
    let end = start.saturating_add(entry.comp_size as usize);
    if end > data.len() {
        return Err(format!(
            "entry data truncated (need {} bytes, {} available)",
            entry.comp_size,
            data.len().saturating_sub(start)
        ));
    }
    let comp = &data[start..end];
    let mut out: Vec<u8> = Vec::new();
    match entry.method {
        0 => out.extend_from_slice(comp),
        8 => {
            let mut dec = flate2::read::DeflateDecoder::new(comp);
            dec.read_to_end(&mut out)
                .map_err(|e| format!("deflate error: {e}"))?;
        }
        12 => {
            let mut dec = bzip2::read::BzDecoder::new(comp);
            dec.read_to_end(&mut out)
                .map_err(|e| format!("bzip2 error: {e}"))?;
        }
        m => return Err(format!("unsupported compression method {m} in rescue mode")),
    }
    if entry.uncomp_size > 0 && out.len() as u64 != entry.uncomp_size {
        return Err(format!(
            "size mismatch: expected {} bytes, got {}",
            entry.uncomp_size,
            out.len()
        ));
    }
    let mut hasher = crc32fast::Hasher::new();
    hasher.update(&out);
    let actual = hasher.finalize();
    if entry.crc32 != 0 && actual != entry.crc32 {
        return Err(format!(
            "CRC mismatch: expected {:#010x}, got {:#010x}",
            entry.crc32, actual
        ));
    }
    Ok(out)
}

fn rescue_entry_info(e: &RescueEntry) -> EntryInfo {
    EntryInfo {
        path: e.name.clone(),
        size: e.uncomp_size,
        packed_size: e.comp_size,
        is_dir: e.is_dir,
        modified: e.modified,
        method: match e.method {
            0 => "Stored".to_string(),
            8 => "Deflated".to_string(),
            12 => "Bzip2".to_string(),
            99 => "AES".to_string(),
            m => format!("Method {m}"),
        },
        encrypted: e.encrypted,
        crc32: Some(e.crc32),
    }
}

fn extract_zip_rescue(
    path: &Path,
    opts: &ExtractOptions,
    progress: &mut ProgressCb,
    conflict: &mut ConflictCb,
) -> Result<ExtractReport> {
    let data = std::fs::read(path)?;
    let scanned = scan_local_headers(&data);
    if scanned.is_empty() {
        return Err(EngineError::corrupt(
            "no readable ZIP local file headers found (not a ZIP file?)",
        ));
    }
    let info = ArchiveInfo {
        format: ArchiveFormat::Zip,
        entries: scanned.iter().map(rescue_entry_info).collect(),
        comment: None,
        total_size: 0,
        total_packed: 0,
    }
    .finish();
    std::fs::create_dir_all(&opts.dest)?;
    let mut ctx = ExtractCtx::new(&info, opts, path);
    ctx.report.rescue_used = true;

    for (entry, scanned_entry) in info.entries.iter().zip(scanned.iter()) {
        if !ctx.is_selected(&entry.path) {
            continue;
        }
        if ctx.is_resume_done(&entry.path) {
            ctx.note_skipped();
            continue;
        }
        match rescue_decompress(&data, scanned_entry) {
            Ok(bytes) => {
                ctx.extract_bytes(entry, &bytes, progress, conflict)?;
            }
            Err(msg) => {
                ctx.tracker.set_current(&entry.path);
                ctx.tracker.checkpoint(progress)?;
                ctx.note_failed(&entry.path, msg);
                ctx.tracker.file_done();
            }
        }
    }
    finish_extract(path, opts, &mut ctx.report);
    Ok(ctx.report)
}

/// Rebuild a ZIP whose central directory is missing/corrupt by scanning
/// local headers and writing a fresh archive with the recoverable entries.
pub fn repair_zip(path: &Path, out_path: &Path) -> Result<RepairReport> {
    let data = std::fs::read(path)?;
    let scanned = scan_local_headers(&data);
    if scanned.is_empty() {
        return Err(EngineError::corrupt(
            "no readable ZIP local file headers found (not a ZIP file?)",
        ));
    }
    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let out_file = File::create(out_path)?;
    let mut writer = ZipWriter::new(out_file);
    let mut report = RepairReport::default();
    for entry in &scanned {
        if entry.is_dir {
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            if writer.add_directory(&entry.name, opts).is_ok() {
                report.entries_recovered += 1;
            } else {
                report.entries_failed.push(entry.name.clone());
            }
            continue;
        }
        match rescue_decompress(&data, entry) {
            Ok(bytes) => {
                let method = if entry.method == 0 {
                    CompressionMethod::Stored
                } else {
                    CompressionMethod::Deflated
                };
                let mut opts = SimpleFileOptions::default()
                    .compression_method(method)
                    .large_file(bytes.len() as u64 >= 0xFFFF_FFFF);
                if let Some(secs) = entry.modified {
                    let (date, time) = unix_to_dos(secs);
                    if let Ok(dt) = zip::DateTime::try_from_msdos(date, time) {
                        opts = opts.last_modified_time(dt);
                    }
                }
                let write_ok = writer
                    .start_file(&entry.name, opts)
                    .and_then(|()| writer.write_all(&bytes).map_err(zip::result::ZipError::Io))
                    .is_ok();
                if write_ok {
                    report.entries_recovered += 1;
                    report.bytes_recovered += bytes.len() as u64;
                } else {
                    report.entries_failed.push(entry.name.clone());
                }
            }
            Err(_) => report.entries_failed.push(entry.name.clone()),
        }
    }
    writer.finish().map_err(|e| map_zip_err(e, false, false))?;
    Ok(report)
}

// ---------------------------------------------------------------------------
// Creation
// ---------------------------------------------------------------------------

fn zip_options_for(level: u8, size: u64, modified: Option<i64>) -> SimpleFileOptions {
    let (method, lvl) = if level == 0 {
        (CompressionMethod::Stored, None)
    } else {
        (CompressionMethod::Deflated, Some(level.min(9) as i64))
    };
    let mut opts = SimpleFileOptions::default()
        .compression_method(method)
        .compression_level(lvl)
        .large_file(size >= 0xFFFF_FFFF)
        .unix_permissions(0o644);
    if let Some(secs) = modified {
        let (date, time) = unix_to_dos(secs);
        if let Ok(dt) = zip::DateTime::try_from_msdos(date, time) {
            opts = opts.last_modified_time(dt);
        }
    }
    opts
}

/// Write a ZIP archive from (source, archive-name) pairs plus optional
/// in-memory extra entries (used for the game-pack manifest).
/// Returns (files_added, bytes_in).
pub fn write_zip<W: Write + Seek>(
    pairs: &[(PathBuf, String)],
    extra_entries: &[(String, Vec<u8>)],
    writer: W,
    opts: &CreateOptions,
    tracker: &mut ProgressTracker,
    progress: &mut ProgressCb,
) -> Result<(usize, u64)> {
    let mut zip = ZipWriter::new(writer);
    if let Some(comment) = &opts.comment {
        zip.set_comment(comment.clone());
    }
    let mut files_added = 0usize;
    let mut bytes_in = 0u64;

    for (src, arc_name) in pairs {
        tracker.set_current(arc_name);
        tracker.checkpoint(progress)?;
        let meta = std::fs::metadata(src)?;
        if meta.is_dir() {
            let dir_opts = SimpleFileOptions::default()
                .compression_method(CompressionMethod::Stored)
                .unix_permissions(0o755);
            zip.add_directory(arc_name, dir_opts)
                .map_err(|e| map_zip_err(e, false, false))?;
            continue;
        }
        let modified = meta.modified().ok().and_then(crate::util::system_time_to_unix);
        let base = zip_options_for(opts.level, meta.len(), modified);
        match &opts.password {
            Some(pw) => {
                let o = base.with_aes_encryption(AesMode::Aes256, pw);
                zip.start_file(arc_name, o)
                    .map_err(|e| map_zip_err(e, false, false))?;
            }
            None => {
                zip.start_file(arc_name, base)
                    .map_err(|e| map_zip_err(e, false, false))?;
            }
        }
        let mut f = File::open(src)?;
        let mut buf = vec![0u8; 256 * 1024];
        loop {
            tracker.checkpoint(progress)?;
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            zip.write_all(&buf[..n])?;
            bytes_in += n as u64;
            tracker.add_bytes(n as u64);
        }
        files_added += 1;
        tracker.file_done();
    }

    for (name, bytes) in extra_entries {
        tracker.set_current(name);
        tracker.checkpoint(progress)?;
        let base = zip_options_for(opts.level, bytes.len() as u64, None);
        match &opts.password {
            Some(pw) => {
                let o = base.with_aes_encryption(AesMode::Aes256, pw);
                zip.start_file(name, o)
                    .map_err(|e| map_zip_err(e, false, false))?;
            }
            None => {
                zip.start_file(name, base)
                    .map_err(|e| map_zip_err(e, false, false))?;
            }
        }
        zip.write_all(bytes)?;
        bytes_in += bytes.len() as u64;
        tracker.add_bytes(bytes.len() as u64);
        files_added += 1;
        tracker.file_done();
    }

    zip.finish().map_err(|e| map_zip_err(e, false, false))?;
    Ok((files_added, bytes_in))
}

// ---------------------------------------------------------------------------
// Test / read entry / comment / delete entries
// ---------------------------------------------------------------------------

pub fn test_zip(path: &Path, password: Option<&str>) -> Result<TestReport> {
    let info = list_zip(path)?;
    let file = File::open(path)?;
    let mut archive = ZipArchive::new(file).map_err(|e| map_zip_err(e, false, false))?;
    let pw_owned = password.map(|s| s.to_string());
    let mut report = TestReport {
        ok: true,
        entries_tested: 0,
        failures: Vec::new(),
    };
    let mut buf = vec![0u8; 256 * 1024];
    for (index, entry) in info.entries.iter().enumerate() {
        if entry.is_dir {
            report.entries_tested += 1;
            continue;
        }
        if entry.encrypted && pw_owned.is_none() {
            return Err(EngineError::PasswordRequired);
        }
        let mut zf = open_zip_entry(&mut archive, index, &pw_owned, entry.encrypted)?;
        let mut read_err: Option<io::Error> = None;
        loop {
            match zf.read(&mut buf) {
                Ok(0) => break,
                Ok(_) => {}
                Err(e) => {
                    read_err = Some(e);
                    break;
                }
            }
        }
        report.entries_tested += 1;
        if let Some(e) = read_err {
            if entry.encrypted && pw_owned.is_some() {
                return Err(EngineError::WrongPassword);
            }
            report.ok = false;
            report.failures.push((entry.path.clone(), e.to_string()));
        }
    }
    Ok(report)
}

pub fn read_entry_zip(
    path: &Path,
    entry_name: &str,
    password: Option<&str>,
    max_bytes: u64,
) -> Result<Vec<u8>> {
    let file = File::open(path)?;
    let mut archive = ZipArchive::new(file).map_err(|e| map_zip_err(e, false, false))?;
    let target = normalize_entry_name(entry_name);
    let index = (0..archive.len())
        .find(|&i| {
            archive
                .name_for_index(i)
                .map(|n| normalize_entry_name(n) == target)
                .unwrap_or(false)
        })
        .ok_or_else(|| EngineError::EntryNotFound(entry_name.to_string()))?;
    let encrypted = archive
        .by_index_raw(index)
        .map(|f| f.encrypted())
        .unwrap_or(false);
    if encrypted && password.is_none() {
        return Err(EngineError::PasswordRequired);
    }
    let pw_owned = password.map(|s| s.to_string());
    let mut zf = open_zip_entry(&mut archive, index, &pw_owned, encrypted)?;
    if zf.is_dir() {
        return Err(EngineError::invalid(format!("{entry_name} is a directory")));
    }
    let mut out = Vec::new();
    let mut limited = (&mut zf).take(max_bytes);
    limited
        .read_to_end(&mut out)
        .map_err(|e| map_zip_io_err(e, encrypted, password.is_some()))?;
    Ok(out)
}

pub fn get_comment_zip(path: &Path) -> Result<Option<String>> {
    let file = File::open(path)?;
    let archive = ZipArchive::new(file).map_err(|e| map_zip_err(e, false, false))?;
    let raw = archive.comment();
    if raw.is_empty() {
        Ok(None)
    } else {
        Ok(Some(String::from_utf8_lossy(raw).to_string()))
    }
}

pub fn set_comment_zip(path: &Path, comment: &str) -> Result<()> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)?;
    let mut writer = ZipWriter::new_append(file).map_err(|e| map_zip_err(e, false, false))?;
    writer.set_comment(comment.to_string());
    writer.finish().map_err(|e| map_zip_err(e, false, false))?;
    Ok(())
}

/// Rebuild the ZIP without `entries_to_delete`, test the rebuild, and only
/// then atomically replace the original.
pub fn delete_entries_zip(path: &Path, entries_to_delete: &[String], password: Option<&str>) -> Result<()> {
    let info = list_zip(path)?;
    let delete_set: std::collections::HashSet<String> =
        entries_to_delete.iter().map(|s| normalize_entry_name(s)).collect();
    let pw_owned = password.map(|s| s.to_string());

    let dir = path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let tmp_path = dir.join(format!(
        ".archiver-rebuild-{}-{}.zip.tmp",
        std::process::id(),
        crate::util::now_unix()
    ));

    let rebuild = (|| -> Result<()> {
        let file = File::open(path)?;
        let mut archive = ZipArchive::new(file).map_err(|e| map_zip_err(e, false, false))?;
        let out = File::create(&tmp_path)?;
        let mut writer = ZipWriter::new(out);
        if let Some(comment) = &info.comment {
            writer.set_comment(comment.clone());
        }
        for (index, entry) in info.entries.iter().enumerate() {
            if delete_set.contains(&entry.path) {
                continue;
            }
            if entry.is_dir {
                let dir_opts = SimpleFileOptions::default()
                    .compression_method(CompressionMethod::Stored)
                    .unix_permissions(0o755);
                writer
                    .add_directory(&entry.path, dir_opts)
                    .map_err(|e| map_zip_err(e, false, false))?;
                continue;
            }
            if entry.encrypted && pw_owned.is_none() {
                return Err(EngineError::PasswordRequired);
            }
            let level = if entry.method == "Stored" { 0 } else { 6 };
            let base = zip_options_for(level, entry.size, entry.modified);
            match (&pw_owned, entry.encrypted) {
                (Some(pw), true) => {
                    let o = base.with_aes_encryption(AesMode::Aes256, pw);
                    writer
                        .start_file(&entry.path, o)
                        .map_err(|e| map_zip_err(e, false, false))?;
                }
                _ => {
                    writer
                        .start_file(&entry.path, base)
                        .map_err(|e| map_zip_err(e, false, false))?;
                }
            }
            let mut zf = open_zip_entry(&mut archive, index, &pw_owned, entry.encrypted)?;
            io::copy(&mut zf, &mut writer)
                .map_err(|e| map_zip_io_err(e, entry.encrypted, pw_owned.is_some()))?;
        }
        writer.finish().map_err(|e| map_zip_err(e, false, false))?;
        Ok(())
    })();

    if let Err(e) = rebuild {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e);
    }
    // Verify before replacing: a failed test leaves the original untouched.
    let test = test_zip(&tmp_path, password)?;
    if !test.ok {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(EngineError::corrupt(format!(
            "rebuilt archive failed verification ({} failures); original untouched",
            test.failures.len()
        )));
    }
    std::fs::rename(&tmp_path, path)?;
    Ok(())
}

/// Seek helper kept for potential SFX-prefix handling in callers.
pub fn zip_archive_offset(path: &Path) -> Result<u64> {
    let file = File::open(path)?;
    let archive = ZipArchive::new(file).map_err(|e| map_zip_err(e, false, false))?;
    Ok(archive.offset())
}
