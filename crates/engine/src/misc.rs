//! Search across archives, benchmarking, and file-list export.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::time::Instant;

use crate::types::*;

/// Case-insensitive substring search over entry paths in many archives.
/// Archives that cannot be listed (corrupt, header-encrypted without a
/// password) are skipped silently.
pub fn search_in_archives(archives: &[PathBuf], query: &str) -> Vec<SearchHit> {
    let needle = query.to_lowercase();
    let mut hits = Vec::new();
    for archive in archives {
        if let Ok(info) = crate::ops::list_archive(archive, None) {
            for entry in &info.entries {
                if entry.path.to_lowercase().contains(&needle) {
                    hits.push(SearchHit {
                        archive: archive.clone(),
                        entry: entry.path.clone(),
                    });
                }
            }
        }
    }
    hits
}

/// Export an archive listing as CSV or aligned text.
pub fn export_file_list(info: &ArchiveInfo, format: ListFormat) -> String {
    match format {
        ListFormat::Csv => {
            let mut out = String::from("path,size,packed_size,method,encrypted,modified,crc32\n");
            for e in &info.entries {
                out.push_str(&format!(
                    "{},{},{},{},{},{},{}\n",
                    csv_escape(&e.path),
                    e.size,
                    e.packed_size,
                    csv_escape(&e.method),
                    e.encrypted,
                    e.modified.map(|m| m.to_string()).unwrap_or_default(),
                    e.crc32.map(|c| format!("{c:08x}")).unwrap_or_default(),
                ));
            }
            out
        }
        ListFormat::Text => {
            let mut out = String::new();
            out.push_str(&format!(
                "Archive: {} format, {} entries, {} bytes ({} packed)\n",
                info.format.name(),
                info.entries.len(),
                info.total_size,
                info.total_packed
            ));
            if let Some(comment) = &info.comment {
                out.push_str(&format!("Comment: {comment}\n"));
            }
            out.push_str(&format!(
                "{:<60} {:>12} {:>12}  {}\n",
                "Path", "Size", "Packed", "Method"
            ));
            for e in &info.entries {
                let marker = if e.encrypted { "*" } else { "" };
                out.push_str(&format!(
                    "{:<60} {:>12} {:>12}  {}{}\n",
                    truncate(&e.path, 60),
                    e.size,
                    e.packed_size,
                    e.method,
                    marker
                ));
            }
            out
        }
    }
}

fn csv_escape(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let cut: String = s.chars().take(max.saturating_sub(3)).collect();
        format!("{cut}...")
    }
}

/// Deterministic pseudo-random + compressible test data (xorshift64*).
fn benchmark_data(size: usize) -> Vec<u8> {
    let mut data = Vec::with_capacity(size);
    let mut state: u64 = 0x9E3779B97F4A7C15;
    let mut next = move || {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        state.wrapping_mul(0x2545F4914F6CDD1D)
    };
    while data.len() < size {
        // Alternate compressible runs with random blocks, like real data.
        let block = (next() % 4096 + 512) as usize;
        if next() % 2 == 0 {
            let byte = (next() % 256) as u8;
            data.extend(std::iter::repeat(byte).take(block));
        } else {
            for _ in 0..block {
                data.push((next() % 256) as u8);
            }
        }
    }
    data.truncate(size);
    data
}

fn mbps(bytes: usize, secs: f64) -> f64 {
    if secs <= 0.0 {
        0.0
    } else {
        (bytes as f64 / (1024.0 * 1024.0)) / secs
    }
}

/// Quick in-memory benchmark: Deflate (level 6) and LZMA2 (via a 7z
/// archive in a temp file) on 8 MiB of mixed pseudo-random data.
pub fn benchmark() -> BenchmarkReport {
    let data = benchmark_data(8 * 1024 * 1024);
    let mut report = BenchmarkReport::default();

    // Deflate
    let t0 = Instant::now();
    let mut compressed = Vec::new();
    {
        let mut enc = flate2::write::DeflateEncoder::new(&mut compressed, flate2::Compression::new(6));
        let _ = enc.write_all(&data);
        let _ = enc.finish();
    }
    report.compress_mbps = mbps(data.len(), t0.elapsed().as_secs_f64());

    let t0 = Instant::now();
    let mut decompressed = Vec::new();
    {
        let mut dec = flate2::read::DeflateDecoder::new(&compressed[..]);
        let _ = dec.read_to_end(&mut decompressed);
    }
    report.decompress_mbps = mbps(decompressed.len(), t0.elapsed().as_secs_f64());

    // LZMA2 via 7z roundtrip in a temp dir.
    if let Ok(dir) = crate::util::make_temp_dir("bench") {
        let src = dir.join("data.bin");
        let arc = dir.join("data.7z");
        if std::fs::write(&src, &data).is_ok() {
            let mut noop = |_p: Progress| Control::Continue;
            let opts = CreateOptions {
                format: CreateFormat::SevenZ,
                level: 6,
                ..Default::default()
            };
            let t0 = Instant::now();
            let created = crate::ops::create_archive(
                std::slice::from_ref(&src),
                &arc,
                &opts,
                &mut noop,
            );
            if created.is_ok() {
                report.lzma2_compress_mbps = Some(mbps(data.len(), t0.elapsed().as_secs_f64()));
                let t0 = Instant::now();
                if crate::ops::read_entry_bytes(&arc, "data.bin", None, u64::MAX).is_ok() {
                    report.lzma2_decompress_mbps =
                        Some(mbps(data.len(), t0.elapsed().as_secs_f64()));
                }
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
    report
}
