//! Duplicate scanning with Carl's exact rule:
//!
//! * A **duplicate** is the same file name/variant AND the same content
//!   (full SHA-256). Only these form removal groups.
//! * Same name, different content: reported separately, never grouped
//!   for removal.
//! * Same content, different name: reported separately as information,
//!   never grouped for removal.
//! * Similar photos (perceptual average-hash) are review-only pairs,
//!   never auto-grouped.
//!
//! This module is report-only: the engine exposes no deletion function.
//!
//! Name-variant normalization strips ` (1)`, ` (2)`, ..., ` - Copy` and
//! ` copy` suffixes (repeatedly, so `photo - Copy (2).jpg` normalizes to
//! `photo.jpg`) before comparing names. The suggested keeper is the
//! highest-numbered variant (`photo (3).jpg` beats `photo.jpg`), falling
//! back to the newest modification time; the suggested clean rename is
//! the normalized name.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::types::{Control, Progress, ProgressCb};
use crate::util::{now_unix, sha256_file, system_time_to_unix, ProgressTracker};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DupeFile {
    pub path: PathBuf,
    /// Exact file name as found on disk.
    pub name: String,
    /// Variant number: 0 for the plain name, N for ` (N)`, 1 for a
    /// bare ` - Copy` / ` copy` suffix.
    pub variant_number: u32,
    pub modified: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DupeGroup {
    /// Normalized name shared by the group (variant suffixes stripped).
    pub normalized_name: String,
    pub sha256: String,
    pub size: u64,
    pub files: Vec<DupeFile>,
    /// Suggested file to keep (highest variant number, else newest).
    pub keeper: PathBuf,
    /// Suggested clean rename for the keeper (numbering stripped).
    pub suggested_clean_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SameNameDifferentContent {
    pub normalized_name: String,
    /// Distinct contents found under this name: (sha256, files).
    pub contents: Vec<(String, Vec<DupeFile>)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SameContentDifferentName {
    pub sha256: String,
    pub size: u64,
    pub files: Vec<DupeFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimilarPair {
    pub a: PathBuf,
    pub b: PathBuf,
    /// Hamming distance between 64-bit average hashes (0 = identical look).
    pub distance: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DupeReport {
    /// True duplicate groups (same normalized name AND same SHA-256).
    pub groups: Vec<DupeGroup>,
    /// Same normalized name with more than one distinct content.
    pub same_name_different_content: Vec<SameNameDifferentContent>,
    /// Same SHA-256 under more than one normalized name.
    pub same_content_different_name: Vec<SameContentDifferentName>,
    /// Visually similar image pairs (review only, never auto-grouped).
    pub similar_photos: Vec<SimilarPair>,
    pub files_scanned: usize,
    pub total_bytes: u64,
    /// Bytes that removing all non-keeper duplicates would reclaim.
    pub reclaimable_bytes: u64,
}

struct ScannedFile {
    file: DupeFile,
    normalized_name: String,
    sha256: String,
    size: u64,
}

/// Strip variant suffixes from a file stem, returning (stem, variant_number).
fn normalize_stem(stem: &str) -> (String, u32) {
    let mut s = stem.trim().to_string();
    let mut variant: u32 = 0;
    loop {
        let lower = s.to_lowercase();
        // " (N)" suffix
        if s.ends_with(')') {
            if let Some(open) = s.rfind(" (") {
                let inside = &s[open + 2..s.len() - 1];
                if !inside.is_empty() && inside.chars().all(|c| c.is_ascii_digit()) {
                    if let Ok(n) = inside.parse::<u32>() {
                        variant = variant.max(n);
                        s = s[..open].trim_end().to_string();
                        continue;
                    }
                }
            }
        }
        if lower.ends_with(" - copy") {
            variant = variant.max(1);
            s = s[..s.len() - " - copy".len()].trim_end().to_string();
            continue;
        }
        if lower.ends_with(" copy") {
            variant = variant.max(1);
            s = s[..s.len() - " copy".len()].trim_end().to_string();
            continue;
        }
        break;
    }
    (s, variant)
}

/// Normalized grouping name for a file name (variant suffixes stripped,
/// extension kept). The returned string preserves the original casing of
/// the surviving stem.
pub fn normalize_file_name(name: &str) -> (String, u32) {
    let path = Path::new(name);
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| name.to_string());
    let ext = path.extension().map(|e| e.to_string_lossy().to_string());
    let (clean_stem, variant) = normalize_stem(&stem);
    let normalized = match ext {
        Some(e) => format!("{clean_stem}.{e}"),
        None => clean_stem,
    };
    (normalized, variant)
}

fn collect_files(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for p in paths {
        if p.is_file() {
            files.push(p.clone());
        } else if p.is_dir() {
            for entry in walkdir::WalkDir::new(p).follow_links(false) {
                if let Ok(entry) = entry {
                    if entry.file_type().is_file() {
                        files.push(entry.path().to_path_buf());
                    }
                }
            }
        }
    }
    files.sort();
    files.dedup();
    files
}

/// 8x8 average hash of an image (JPEG/PNG). Returns None when the file
/// cannot be decoded as an image.
fn average_hash(path: &Path) -> Option<u64> {
    let img = image::open(path).ok()?;
    let small = img
        .grayscale()
        .resize_exact(8, 8, image::imageops::FilterType::Triangle)
        .to_luma8();
    let pixels: Vec<u8> = small.pixels().map(|p| p.0[0]).collect();
    if pixels.len() != 64 {
        return None;
    }
    let avg = pixels.iter().map(|&p| p as u64).sum::<u64>() / 64;
    let mut hash: u64 = 0;
    for (i, &p) in pixels.iter().enumerate() {
        if (p as u64) >= avg {
            hash |= 1u64 << i;
        }
    }
    Some(hash)
}

fn is_image(path: &Path) -> bool {
    matches!(
        path.extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .as_deref(),
        Some("jpg") | Some("jpeg") | Some("png")
    )
}

/// Scan files/directories for duplicates (report only).
pub fn dupe_scan(paths: &[PathBuf], progress: &mut ProgressCb) -> Result<DupeReport> {
    let files = collect_files(paths);
    let total_bytes: u64 = files
        .iter()
        .filter_map(|f| std::fs::metadata(f).ok())
        .map(|m| m.len())
        .sum();
    let mut tracker = ProgressTracker::new(
        total_bytes,
        files.len(),
        std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
    );

    // Hash in parallel (rayon), then report progress in file order. The
    // progress callback itself is not Sync, so it is only invoked from
    // this thread; hashing is the expensive part and runs wide.
    use rayon::prelude::*;
    let hashed: Vec<Option<ScannedFile>> = files
        .par_iter()
        .map(|path| {
            let meta = std::fs::metadata(path).ok()?;
            let sha = sha256_file(path).ok()?;
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let (normalized_name, variant_number) = normalize_file_name(&name);
            Some(ScannedFile {
                file: DupeFile {
                    path: path.clone(),
                    name,
                    variant_number,
                    modified: meta.modified().ok().and_then(system_time_to_unix),
                },
                normalized_name,
                sha256: sha,
                size: meta.len(),
            })
        })
        .collect();

    let mut scanned: Vec<ScannedFile> = Vec::new();
    for item in hashed {
        if let Some(s) = item {
            tracker.set_current(&s.file.name);
            tracker.add_bytes(s.size);
            tracker.file_done();
            if let Err(e) = tracker.checkpoint(progress) {
                return Err(e);
            }
            scanned.push(s);
        }
    }
    // Final progress tick.
    let _ = progress(Progress {
        done_bytes: tracker.done_bytes,
        total_bytes,
        current_file: String::new(),
        files_done: scanned.len(),
        files_total: files.len(),
        bytes_per_sec: 0.0,
    });
    let _ = Control::Continue;
    let _ = now_unix();

    // --- True duplicate groups: (normalized name lowercased, sha256) ---
    let mut by_name_hash: HashMap<(String, String), Vec<&ScannedFile>> = HashMap::new();
    for s in &scanned {
        by_name_hash
            .entry((s.normalized_name.to_lowercase(), s.sha256.clone()))
            .or_default()
            .push(s);
    }
    let mut groups: Vec<DupeGroup> = Vec::new();
    let mut reclaimable: u64 = 0;
    for ((_name_key, sha), members) in by_name_hash.iter() {
        if members.len() < 2 {
            continue;
        }
        let size = members[0].size;
        reclaimable += size * (members.len() as u64 - 1);
        let keeper = members
            .iter()
            .max_by(|a, b| {
                a.file
                    .variant_number
                    .cmp(&b.file.variant_number)
                    .then(a.file.modified.cmp(&b.file.modified))
            })
            .unwrap();
        let mut dupe_files: Vec<DupeFile> = members.iter().map(|m| m.file.clone()).collect();
        dupe_files.sort_by(|a, b| a.path.cmp(&b.path));
        groups.push(DupeGroup {
            normalized_name: members[0].normalized_name.clone(),
            sha256: sha.clone(),
            size,
            files: dupe_files,
            keeper: keeper.file.path.clone(),
            suggested_clean_name: keeper.normalized_name.clone(),
        });
    }
    groups.sort_by(|a, b| a.normalized_name.cmp(&b.normalized_name));

    // --- Same normalized name, different content ---
    let mut by_name: HashMap<String, Vec<&ScannedFile>> = HashMap::new();
    for s in &scanned {
        by_name
            .entry(s.normalized_name.to_lowercase())
            .or_default()
            .push(s);
    }
    let mut same_name_different_content: Vec<SameNameDifferentContent> = Vec::new();
    for (_key, members) in by_name.iter() {
        let mut by_hash: HashMap<String, Vec<DupeFile>> = HashMap::new();
        for m in members {
            by_hash.entry(m.sha256.clone()).or_default().push(m.file.clone());
        }
        if by_hash.len() > 1 {
            let mut contents: Vec<(String, Vec<DupeFile>)> = by_hash.into_iter().collect();
            contents.sort_by(|a, b| a.0.cmp(&b.0));
            same_name_different_content.push(SameNameDifferentContent {
                normalized_name: members[0].normalized_name.clone(),
                contents,
            });
        }
    }
    same_name_different_content.sort_by(|a, b| a.normalized_name.cmp(&b.normalized_name));

    // --- Same content, different normalized name ---
    let mut by_hash: HashMap<String, Vec<&ScannedFile>> = HashMap::new();
    for s in &scanned {
        by_hash.entry(s.sha256.clone()).or_default().push(s);
    }
    let mut same_content_different_name: Vec<SameContentDifferentName> = Vec::new();
    for (sha, members) in by_hash.iter() {
        let distinct_names: std::collections::HashSet<String> = members
            .iter()
            .map(|m| m.normalized_name.to_lowercase())
            .collect();
        if members.len() > 1 && distinct_names.len() > 1 {
            let mut dupe_files: Vec<DupeFile> = members.iter().map(|m| m.file.clone()).collect();
            dupe_files.sort_by(|a, b| a.path.cmp(&b.path));
            same_content_different_name.push(SameContentDifferentName {
                sha256: sha.clone(),
                size: members[0].size,
                files: dupe_files,
            });
        }
    }
    same_content_different_name.sort_by(|a, b| a.sha256.cmp(&b.sha256));

    // --- Similar photos (review only) ---
    let images: Vec<(&ScannedFile, u64)> = scanned
        .iter()
        .filter(|s| is_image(&s.file.path))
        .filter_map(|s| average_hash(&s.file.path).map(|h| (s, h)))
        .collect();
    let mut similar_photos: Vec<SimilarPair> = Vec::new();
    for i in 0..images.len() {
        for j in (i + 1)..images.len() {
            let (a, ha) = images[i];
            let (b, hb) = images[j];
            if a.sha256 == b.sha256 {
                continue; // identical files are covered by the lists above
            }
            let distance = (ha ^ hb).count_ones();
            if distance <= 10 {
                similar_photos.push(SimilarPair {
                    a: a.file.path.clone(),
                    b: b.file.path.clone(),
                    distance,
                });
            }
        }
    }
    similar_photos.sort_by_key(|p| p.distance);

    Ok(DupeReport {
        groups,
        same_name_different_content,
        same_content_different_name,
        similar_photos,
        files_scanned: scanned.len(),
        total_bytes,
        reclaimable_bytes: reclaimable,
    })
}
