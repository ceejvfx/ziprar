//! Top-level operations that dispatch to the format backends.

use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};

use crate::detect::{detect_format, resolve_archive};
use crate::error::{EngineError, Result};
use crate::types::*;
use crate::util::{collect_sources, make_temp_dir, ProgressTracker};
use crate::{iso_ops, rar_ops, sevenz_ops, tar_ops, zip_ops};

/// List an archive's entries. Encrypted ZIP entries list without a
/// password; header-encrypted 7z/RAR archives need the password to list.
pub fn list_archive(path: &Path, password: Option<&str>) -> Result<ArchiveInfo> {
    let resolved = resolve_archive(path)?;
    let format = detect_format(&resolved.path);
    match format {
        ArchiveFormat::Zip => zip_ops::list_zip(&resolved.path),
        ArchiveFormat::SevenZ => sevenz_ops::list_7z(&resolved.path, password),
        ArchiveFormat::Rar => rar_ops::list_rar(path, password),
        ArchiveFormat::Iso => iso_ops::list_iso(&resolved.path),
        f if f.is_tar_family() => tar_ops::list_tar(&resolved.path, f),
        f if f.is_single_file() => tar_ops::list_single(&resolved.path, f),
        _ => Err(EngineError::unsupported(format!(
            "unrecognized archive format: {}",
            path.display()
        ))),
    }
}

/// Extract an archive according to `opts`.
///
/// Every entry path is sanitized before writing (zip-slip protection):
/// absolute paths and drive prefixes are stripped and `..` components can
/// never escape `opts.dest`.
pub fn extract(
    path: &Path,
    opts: &ExtractOptions,
    progress: &mut ProgressCb,
    conflict: &mut ConflictCb,
) -> Result<ExtractReport> {
    if opts.dest.as_os_str().is_empty() {
        return Err(EngineError::invalid("extraction destination is empty"));
    }
    let format = detect_format(path);
    if opts.low_space && format != ArchiveFormat::Zip {
        // Documented fallback: low-space truncation is ZIP-only.
        let mut normal = opts.clone();
        normal.low_space = false;
        let mut report = extract(path, &normal, progress, conflict)?;
        report.low_space_fallback = true;
        return Ok(report);
    }
    if opts.low_space && !opts.keep_zip {
        // Low-space truncates the original file, so it cannot run on a
        // split set (which would need reassembly first).
        if crate::detect::split_volumes(path).is_some() {
            return Err(EngineError::unsupported(
                "low-space extraction is not supported for split archives",
            ));
        }
        return zip_ops::extract_zip(path, opts, progress, conflict);
    }
    let resolved = resolve_archive(path)?;
    match format {
        ArchiveFormat::Zip => zip_ops::extract_zip(&resolved.path, opts, progress, conflict),
        ArchiveFormat::SevenZ => sevenz_ops::extract_7z(&resolved.path, opts, progress, conflict),
        ArchiveFormat::Rar => rar_ops::extract_rar(path, opts, progress, conflict),
        ArchiveFormat::Iso => {
            // A split ISO extracts from a joined temp file; never let
            // delete-source-after claim it deleted the real volumes.
            if resolved.is_split && opts.delete_source_after {
                let mut guarded = opts.clone();
                guarded.delete_source_after = false;
                iso_ops::extract_iso(&resolved.path, &guarded, progress, conflict)
            } else {
                iso_ops::extract_iso(&resolved.path, opts, progress, conflict)
            }
        }
        f if f.is_tar_family() => tar_ops::extract_tar(&resolved.path, f, opts, progress, conflict),
        f if f.is_single_file() => tar_ops::extract_single(&resolved.path, f, opts, progress, conflict),
        _ => Err(EngineError::unsupported(format!(
            "unrecognized archive format: {}",
            path.display()
        ))),
    }
}

/// Test an archive by reading every entry fully and verifying CRCs where
/// the format provides them. Password problems return
/// [`EngineError::PasswordRequired`]/[`EngineError::WrongPassword`];
/// per-entry corruption is reported in the returned [`TestReport`].
pub fn test_archive(path: &Path, password: Option<&str>) -> Result<TestReport> {
    let resolved = resolve_archive(path)?;
    let format = detect_format(&resolved.path);
    match format {
        ArchiveFormat::Zip => zip_ops::test_zip(&resolved.path, password),
        ArchiveFormat::SevenZ => sevenz_ops::test_7z(&resolved.path, password),
        ArchiveFormat::Rar => rar_ops::test_rar(path, password),
        ArchiveFormat::Iso => iso_ops::test_iso(&resolved.path),
        f if f.is_tar_family() => tar_ops::test_tar(&resolved.path, f),
        f if f.is_single_file() => tar_ops::test_single(&resolved.path, f),
        _ => Err(EngineError::unsupported(format!(
            "unrecognized archive format: {}",
            path.display()
        ))),
    }
}

/// Create a ZIP, 7z or RAR archive from files/directories. RAR
/// creation runs the user's own RARLAB Rar tool (see `rar_create`)
/// and fails with [`EngineError::RarToolNotFound`] when it is absent.
///
/// Directory sources contribute their own name as the archive root.
/// With `split_size`, the finished archive is written as raw volumes
/// `out.001`, `out.002`, ... (reassembly = concatenation, the scheme
/// 7-Zip uses); the engine reads such sets back when given the `.001`
/// volume or the base path.
pub fn create_archive(
    sources: &[PathBuf],
    out: &Path,
    opts: &CreateOptions,
    progress: &mut ProgressCb,
) -> Result<CreateReport> {
    if sources.is_empty() {
        return Err(EngineError::invalid("no source files given"));
    }
    let pairs = collect_sources(sources)?;
    create_from_pairs(&pairs, &[], out, opts, progress)
}

/// Shared creation path used by `create_archive` and game packs.
pub fn create_from_pairs(
    pairs: &[(PathBuf, String)],
    extra_entries: &[(String, Vec<u8>)],
    out: &Path,
    opts: &CreateOptions,
    progress: &mut ProgressCb,
) -> Result<CreateReport> {
    if let Some(parent) = out.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let total_in: u64 = pairs
        .iter()
        .filter_map(|(p, _)| std::fs::metadata(p).ok())
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .sum::<u64>()
        + extra_entries.iter().map(|(_, b)| b.len() as u64).sum::<u64>();
    let files_total = pairs
        .iter()
        .filter(|(p, _)| p.is_file())
        .count()
        + extra_entries.len();
    let mut tracker = ProgressTracker::new(
        total_in,
        files_total,
        opts.paused.clone(),
        opts.cancelled.clone(),
    );

    // RAR creation is delegated to the user's RARLAB Rar tool,
    // which handles splitting natively (`.partN.rar` volumes).
    let (files_added, bytes_in, volumes, bytes_out) = match opts.format {
        CreateFormat::Rar => {
            crate::rar_create::create_rar(pairs, extra_entries, out, opts, &mut tracker, progress)?
        }
        CreateFormat::Zip | CreateFormat::SevenZ => {
            // Write to a temp file first when splitting, so volumes
            // are exact slices of a finished archive.
            let (write_path, temp_guard) = match opts.split_size {
                Some(_) => {
                    let dir = make_temp_dir("create")?;
                    let tmp = dir.join("archive.tmp");
                    (tmp.clone(), Some(dir))
                }
                None => (out.to_path_buf(), None),
            };
            let (files_added, bytes_in) = match opts.format {
                CreateFormat::Zip => {
                    let file = std::fs::File::create(&write_path)?;
                    zip_ops::write_zip(pairs, extra_entries, file, opts, &mut tracker, progress)?
                }
                _ => sevenz_ops::write_7z(
                    pairs,
                    extra_entries,
                    &write_path,
                    opts,
                    &mut tracker,
                    progress,
                )?,
            };
            let (volumes, bytes_out) = match opts.split_size {
                Some(split) if split > 0 => {
                    let volumes = split_file(&write_path, out, split)?;
                    let bytes_out = volumes
                        .iter()
                        .filter_map(|v| std::fs::metadata(v).ok())
                        .map(|m| m.len())
                        .sum();
                    (volumes, bytes_out)
                }
                _ => (
                    Vec::new(),
                    std::fs::metadata(out).map(|m| m.len()).unwrap_or(0),
                ),
            };
            if let Some(dir) = temp_guard {
                let _ = std::fs::remove_dir_all(dir);
            }
            (files_added, bytes_in, volumes, bytes_out)
        }
    };

    let mut report = CreateReport {
        files_added,
        bytes_in,
        bytes_out,
        volumes,
        ..Default::default()
    };

    if opts.verify_after {
        let test_target = if report.volumes.is_empty() {
            out.to_path_buf()
        } else {
            report.volumes[0].clone()
        };
        let test = test_archive(&test_target, opts.password.as_deref())?;
        if !test.ok {
            return Err(EngineError::corrupt(format!(
                "created archive failed verification: {:?}",
                test.failures
            )));
        }
        report.verified = true;
    }

    if opts.manifest_sidecar {
        let manifest_path = manifest_sidecar_path(out);
        write_manifest_sidecar(pairs, extra_entries, out, &manifest_path)?;
        report.manifest_path = Some(manifest_path);
    }

    Ok(report)
}

fn split_file(src: &Path, out_base: &Path, split_size: u64) -> Result<Vec<PathBuf>> {
    let mut input = std::fs::File::open(src)?;
    let mut volumes = Vec::new();
    let mut buf = vec![0u8; 128 * 1024];
    let mut index = 1u32;
    loop {
        let vol_path = PathBuf::from(format!("{}.{:03}", out_base.display(), index));
        let mut vol = std::fs::File::create(&vol_path)?;
        let mut remaining = split_size;
        let mut wrote_any = false;
        while remaining > 0 {
            let to_read = remaining.min(buf.len() as u64) as usize;
            let n = input.read(&mut buf[..to_read])?;
            if n == 0 {
                break;
            }
            vol.write_all(&buf[..n])?;
            remaining -= n as u64;
            wrote_any = true;
        }
        vol.flush()?;
        drop(vol);
        if !wrote_any {
            let _ = std::fs::remove_file(&vol_path);
            break;
        }
        volumes.push(vol_path);
        index += 1;
        // Peek: stop when the input is exhausted.
        let pos = input.stream_position()?;
        let len = input.metadata()?.len();
        if pos >= len {
            break;
        }
    }
    if volumes.is_empty() {
        // Zero-byte archive: still emit one empty volume for predictability.
        let vol_path = PathBuf::from(format!("{}.001", out_base.display()));
        std::fs::File::create(&vol_path)?;
        volumes.push(vol_path);
    }
    Ok(volumes)
}

pub fn manifest_sidecar_path(out: &Path) -> PathBuf {
    PathBuf::from(format!("{}.sha256.json", out.display()))
}

fn write_manifest_sidecar(
    pairs: &[(PathBuf, String)],
    extra_entries: &[(String, Vec<u8>)],
    out: &Path,
    manifest_path: &Path,
) -> Result<()> {
    let mut files = Vec::new();
    for (src, arc_name) in pairs {
        if src.is_file() {
            files.push(serde_json::json!({
                "path": arc_name,
                "size": std::fs::metadata(src).map(|m| m.len()).unwrap_or(0),
                "sha256": crate::util::sha256_file(src)?,
            }));
        }
    }
    for (name, bytes) in extra_entries {
        files.push(serde_json::json!({
            "path": name,
            "size": bytes.len(),
            "sha256": crate::util::sha256_bytes(bytes),
        }));
    }
    let doc = serde_json::json!({
        "archive": out.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
        "created_unix": crate::util::now_unix(),
        "files": files,
    });
    std::fs::write(manifest_path, serde_json::to_string_pretty(&doc).unwrap_or_default())?;
    Ok(())
}

/// Delete entries from a ZIP or 7z archive. The archive is rebuilt
/// without the entries, the rebuild is fully tested, and the original is
/// replaced only when the test passes. RAR, TAR-family and ISO
/// archives return [`EngineError::Unsupported`].
pub fn delete_entries(path: &Path, entries_to_delete: &[String], password: Option<&str>) -> Result<()> {
    if crate::detect::split_volumes(path).is_some() {
        return Err(EngineError::unsupported(
            "deleting entries from split archives is not supported",
        ));
    }
    match detect_format(path) {
        ArchiveFormat::Zip => zip_ops::delete_entries_zip(path, entries_to_delete, password),
        ArchiveFormat::SevenZ => sevenz_ops::delete_entries_7z(path, entries_to_delete, password),
        ArchiveFormat::Rar => Err(EngineError::unsupported(
            "RAR archives cannot be modified in place; convert to ZIP/7z first, or recreate the RAR",
        )),
        ArchiveFormat::Iso => Err(EngineError::unsupported(
            "ISO disc images are read-only; extract the files you need, or convert the image to ZIP/7z first",
        )),
        f if f.is_tar_family() || f.is_single_file() => Err(EngineError::unsupported(format!(
            "deleting entries from {} archives is not supported; convert to ZIP/7z first",
            f.name()
        ))),
        _ => Err(EngineError::unsupported("unrecognized archive format")),
    }
}

/// Convert an archive to ZIP, 7z or RAR by extracting to a temp directory and
/// re-creating. A ZIP comment is preserved. When `password` is given it
/// decrypts the source and encrypts the result with the same password.
pub fn convert_archive(
    path: &Path,
    out_format: CreateFormat,
    out_path: &Path,
    password: Option<&str>,
    rar_tool: Option<&Path>,
    progress: &mut ProgressCb,
) -> Result<CreateReport> {
    let comment = get_comment(path).ok().flatten();
    let stage = make_temp_dir("convert")?;
    let result = (|| -> Result<CreateReport> {
        let extract_opts = ExtractOptions {
            dest: stage.clone(),
            password: password.map(|s| s.to_string()),
            conflict: ConflictPolicy::Replace,
            ..Default::default()
        };
        let mut conflict = |_p: &Path| ConflictDecision::Replace;
        let report = extract(path, &extract_opts, progress, &mut conflict)?;
        if !report.failed.is_empty() {
            return Err(EngineError::corrupt(format!(
                "conversion aborted: {} entries failed to extract: {:?}",
                report.failed.len(),
                report.failed
            )));
        }
        // Sources are the top-level items of the staging dir.
        let mut sources: Vec<PathBuf> = Vec::new();
        for entry in std::fs::read_dir(&stage)? {
            sources.push(entry?.path());
        }
        sources.sort();
        if sources.is_empty() {
            // Empty archive converts to an empty archive.
            let create_opts = CreateOptions {
                format: out_format,
                password: password.map(|s| s.to_string()),
                comment,
                rar_tool: rar_tool.map(|p| p.to_path_buf()),
                ..Default::default()
            };
            return create_from_pairs(&[], &[], out_path, &create_opts, progress);
        }
        let create_opts = CreateOptions {
            format: out_format,
            password: password.map(|s| s.to_string()),
            comment,
            verify_after: true,
            rar_tool: rar_tool.map(|p| p.to_path_buf()),
            ..Default::default()
        };
        create_archive(&sources, out_path, &create_opts, progress)
    })();
    let _ = std::fs::remove_dir_all(&stage);
    result
}

/// Read one entry's bytes (for preview), capped at `max_bytes`.
/// Entries larger than the cap are truncated to the cap.
pub fn read_entry_bytes(
    path: &Path,
    entry: &str,
    password: Option<&str>,
    max_bytes: u64,
) -> Result<Vec<u8>> {
    let resolved = resolve_archive(path)?;
    let format = detect_format(&resolved.path);
    match format {
        ArchiveFormat::Zip => zip_ops::read_entry_zip(&resolved.path, entry, password, max_bytes),
        ArchiveFormat::SevenZ => sevenz_ops::read_entry_7z(&resolved.path, entry, password, max_bytes),
        ArchiveFormat::Rar => rar_ops::read_entry_rar(path, entry, password, max_bytes),
        ArchiveFormat::Iso => iso_ops::read_entry_iso(&resolved.path, entry, max_bytes),
        f if f.is_tar_family() => tar_ops::read_entry_tar(&resolved.path, f, entry, max_bytes),
        f if f.is_single_file() => tar_ops::read_entry_single(&resolved.path, f, entry, max_bytes),
        _ => Err(EngineError::unsupported("unrecognized archive format")),
    }
}

/// Extract one entry to a temp file and return its path. Used for nested
/// archives (list the returned file), media preview and drag-out.
pub fn extract_entry_to_temp(path: &Path, entry: &str, password: Option<&str>) -> Result<PathBuf> {
    // ISO entries can be several GiB (install images); stream those
    // to the temp file instead of loading them into memory.
    {
        let resolved = resolve_archive(path)?;
        if detect_format(&resolved.path) == ArchiveFormat::Iso {
            return iso_ops::extract_entry_to_temp_iso(&resolved.path, entry);
        }
    }
    let bytes = read_entry_bytes(path, entry, password, u64::MAX)?;
    let dir = make_temp_dir("entry")?;
    let rel = crate::util::sanitize_entry_path(entry)
        .ok_or_else(|| EngineError::invalid(format!("unsafe entry path: {entry}")))?;
    let out = crate::util::safe_join(&dir, &rel)
        .ok_or_else(|| EngineError::invalid(format!("unsafe entry path: {entry}")))?;
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&out, &bytes)?;
    Ok(out)
}

/// Get the archive comment (ZIP only; other formats return `None`).
pub fn get_comment(path: &Path) -> Result<Option<String>> {
    match detect_format(path) {
        ArchiveFormat::Zip => zip_ops::get_comment_zip(path),
        ArchiveFormat::Unknown => Err(EngineError::unsupported("unrecognized archive format")),
        _ => Ok(None),
    }
}

/// Set the archive comment. ZIP only: 7z has no comment support in the
/// underlying library, and RAR/TAR comments are not writable here.
pub fn set_comment(path: &Path, comment: &str) -> Result<()> {
    match detect_format(path) {
        ArchiveFormat::Zip => zip_ops::set_comment_zip(path, comment),
        ArchiveFormat::SevenZ => Err(EngineError::unsupported(
            "7z archives do not support comments",
        )),
        f => Err(EngineError::unsupported(format!(
            "{} archives do not support writable comments",
            f.name()
        ))),
    }
}

/// Repair a ZIP whose central directory is missing or corrupt.
pub fn repair_zip(path: &Path, out_path: &Path) -> Result<RepairReport> {
    zip_ops::repair_zip(path, out_path)
}
