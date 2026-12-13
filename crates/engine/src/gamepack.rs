//! Game packs: one archive holding a game folder plus its save folders,
//! with an embedded `manifest.json` (per-file SHA-256 + original roots).
//! Restore verifies every hash while extracting and asks through the
//! conflict callback before overwriting existing files.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{EngineError, Result};
use crate::types::*;
use crate::util::{path_to_archive_name, sha256_bytes, sha256_file};

pub const MANIFEST_NAME: &str = "manifest.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GamePackFile {
    /// Archive-internal path.
    pub path: String,
    /// Root label: "game" or "saves/<save-dir-name>".
    pub root: String,
    /// Path relative to the root.
    pub relative: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GamePackManifest {
    pub version: u32,
    pub created_unix: i64,
    /// Original root paths as recorded at pack time (informational).
    pub roots: Vec<(String, String)>,
    pub files: Vec<GamePackFile>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GamePackRestoreReport {
    pub files_restored: usize,
    pub verified: usize,
    pub skipped: usize,
    pub failed: Vec<(String, String)>,
}

/// Create a game pack: `game_dir` is stored under `game/`, each save dir
/// under `saves/<dir-name>/`, plus `manifest.json` at the archive root.
pub fn game_pack_create(
    game_dir: &Path,
    save_dirs: &[PathBuf],
    out: &Path,
    opts: &CreateOptions,
    progress: &mut ProgressCb,
) -> Result<CreateReport> {
    if !game_dir.is_dir() {
        return Err(EngineError::invalid(format!(
            "game directory not found: {}",
            game_dir.display()
        )));
    }
    let mut pairs: Vec<(PathBuf, String)> = Vec::new();
    let mut files: Vec<GamePackFile> = Vec::new();
    let mut roots: Vec<(String, String)> = vec![(
        "game".to_string(),
        game_dir.to_string_lossy().to_string(),
    )];

    let add_root = |root_dir: &Path, label: &str, pairs: &mut Vec<(PathBuf, String)>, files: &mut Vec<GamePackFile>| -> Result<()> {
        for entry in walkdir::WalkDir::new(root_dir).follow_links(false) {
            let entry = entry.map_err(|e| EngineError::other(format!("walk: {e}")))?;
            let path = entry.path().to_path_buf();
            let rel = path.strip_prefix(root_dir).unwrap_or(&path);
            if rel.as_os_str().is_empty() {
                continue;
            }
            let rel_name = path_to_archive_name(rel);
            let arc_name = format!("{label}/{rel_name}");
            if entry.file_type().is_dir() {
                pairs.push((path, arc_name));
            } else if entry.file_type().is_file() {
                files.push(GamePackFile {
                    path: arc_name.clone(),
                    root: label.to_string(),
                    relative: rel_name,
                    size: std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0),
                    sha256: sha256_file(&path)?,
                });
                pairs.push((path, arc_name));
            }
        }
        Ok(())
    };

    add_root(game_dir, "game", &mut pairs, &mut files)?;
    for save_dir in save_dirs {
        if !save_dir.is_dir() {
            return Err(EngineError::invalid(format!(
                "save directory not found: {}",
                save_dir.display()
            )));
        }
        let name = save_dir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "save".to_string());
        let label = format!("saves/{name}");
        roots.push((label.clone(), save_dir.to_string_lossy().to_string()));
        add_root(save_dir, &label, &mut pairs, &mut files)?;
    }
    pairs.sort_by(|a, b| a.1.cmp(&b.1));
    files.sort_by(|a, b| a.path.cmp(&b.path));

    let manifest = GamePackManifest {
        version: 1,
        created_unix: crate::util::now_unix(),
        roots,
        files,
    };
    let manifest_bytes = serde_json::to_string_pretty(&manifest)
        .map_err(|e| EngineError::other(format!("manifest: {e}")))?
        .into_bytes();
    let extra = vec![(MANIFEST_NAME.to_string(), manifest_bytes)];
    crate::ops::create_from_pairs(&pairs, &extra, out, opts, progress)
}

/// Read and parse the manifest embedded in a game pack.
pub fn game_pack_manifest(pack: &Path, password: Option<&str>) -> Result<GamePackManifest> {
    let bytes = crate::ops::read_entry_bytes(pack, MANIFEST_NAME, password, 64 * 1024 * 1024)
        .map_err(|e| match e {
            EngineError::EntryNotFound(_) => EngineError::invalid(format!(
                "{} is not a game pack (no {MANIFEST_NAME})",
                pack.display()
            )),
            other => other,
        })?;
    serde_json::from_slice(&bytes)
        .map_err(|e| EngineError::corrupt(format!("bad game-pack manifest: {e}")))
}

/// Restore a game pack: game files go to `target_game_dir`, save files to
/// `target_save_root/<save-dir-name>/`. Every file's SHA-256 is verified
/// against the manifest; mismatches are reported and the bad file is
/// removed. Existing files trigger the conflict callback first.
pub fn game_pack_restore(
    pack: &Path,
    target_game_dir: &Path,
    target_save_root: &Path,
    password: Option<&str>,
    conflict: &mut ConflictCb,
    progress: &mut ProgressCb,
) -> Result<GamePackRestoreReport> {
    let manifest = game_pack_manifest(pack, password)?;
    let total_bytes: u64 = manifest.files.iter().map(|f| f.size).sum();
    let mut tracker = crate::util::ProgressTracker::new(
        total_bytes,
        manifest.files.len(),
        std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
    );
    let mut report = GamePackRestoreReport::default();
    let mut resolver = crate::util::ConflictResolver::new(ConflictPolicy::Ask);

    for file in &manifest.files {
        tracker.set_current(&file.path);
        tracker.checkpoint(progress)?;
        let dest_root = if file.root == "game" {
            target_game_dir.to_path_buf()
        } else if let Some(save_name) = file.root.strip_prefix("saves/") {
            target_save_root.join(save_name)
        } else {
            report
                .failed
                .push((file.path.clone(), format!("unknown root {}", file.root)));
            continue;
        };
        let Some(rel) = crate::util::sanitize_entry_path(&file.relative) else {
            report
                .failed
                .push((file.path.clone(), "unsafe path in manifest".to_string()));
            continue;
        };
        let Some(target) = crate::util::safe_join(&dest_root, &rel) else {
            report
                .failed
                .push((file.path.clone(), "unsafe path in manifest".to_string()));
            continue;
        };
        let write_path = match resolver.resolve(&target, conflict) {
            crate::util::ResolvedConflict::Write(p) => p,
            crate::util::ResolvedConflict::Skip => {
                report.skipped += 1;
                tracker.file_done();
                continue;
            }
        };
        let bytes = match crate::ops::read_entry_bytes(pack, &file.path, password, u64::MAX) {
            Ok(b) => b,
            Err(e) => {
                report.failed.push((file.path.clone(), e.to_string()));
                tracker.file_done();
                continue;
            }
        };
        let actual = sha256_bytes(&bytes);
        if actual != file.sha256 {
            report.failed.push((
                file.path.clone(),
                format!("SHA-256 mismatch: manifest {}, actual {actual}", file.sha256),
            ));
            tracker.file_done();
            continue;
        }
        if let Some(parent) = write_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&write_path, &bytes)?;
        tracker.add_bytes(bytes.len() as u64);
        tracker.file_done();
        report.files_restored += 1;
        report.verified += 1;
    }
    Ok(report)
}
