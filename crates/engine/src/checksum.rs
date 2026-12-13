//! File checksums and `.sha256` / `.md5` checksum-file verification.

use std::io::Read;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::error::Result;
use crate::types::ChecksumAlgo;
use crate::util::hex_lower;

/// Hex checksum of a file (lowercase).
pub fn checksum_file(path: &Path, algo: ChecksumAlgo) -> Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut buf = vec![0u8; 128 * 1024];
    match algo {
        ChecksumAlgo::Sha256 => {
            let mut hasher = Sha256::new();
            loop {
                let n = f.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
            }
            Ok(hex_lower(&hasher.finalize()))
        }
        ChecksumAlgo::Md5 => {
            let mut ctx = md5::Context::new();
            loop {
                let n = f.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                ctx.consume(&buf[..n]);
            }
            Ok(format!("{:x}", ctx.compute()))
        }
    }
}

/// Verify a GNU-style checksum file (`.sha256`, `.md5`, `SHA256SUMS`, ...).
///
/// Supported line formats:
/// - `<hex>  <filename>` and `<hex> *<filename>` (GNU coreutils)
/// - `SHA256 (<filename>) = <hex>` / `MD5 (<filename>) = <hex>` (BSD)
///
/// The algorithm is inferred from the hash length (64 = SHA-256, 32 = MD5).
/// Filenames resolve relative to the checksum file's directory.
/// Returns one `(path, ok, detail)` per listed file; `detail` is the
/// computed hash on success or an error message on failure.
pub fn verify_checksum_file(checksum_file_path: &Path) -> Result<Vec<(PathBuf, bool, String)>> {
    let text = std::fs::read_to_string(checksum_file_path)?;
    let base_dir = checksum_file_path
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_default();
    let mut results = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((expected, filename)) = parse_checksum_line(line) else {
            continue;
        };
        let algo = match expected.len() {
            64 => ChecksumAlgo::Sha256,
            32 => ChecksumAlgo::Md5,
            _ => {
                results.push((
                    base_dir.join(&filename),
                    false,
                    format!("unrecognized hash length {}", expected.len()),
                ));
                continue;
            }
        };
        let file_path = if Path::new(&filename).is_absolute() {
            PathBuf::from(&filename)
        } else {
            base_dir.join(&filename)
        };
        match checksum_file(&file_path, algo) {
            Ok(actual) => {
                let ok = actual.eq_ignore_ascii_case(&expected);
                let detail = if ok {
                    actual
                } else {
                    format!("hash mismatch: expected {expected}, got {actual}")
                };
                results.push((file_path, ok, detail));
            }
            Err(e) => results.push((file_path, false, e.to_string())),
        }
    }
    Ok(results)
}

fn parse_checksum_line(line: &str) -> Option<(String, String)> {
    // BSD: SHA256 (file) = hex
    if let Some(open) = line.find('(') {
        if let Some(close) = line.find(") = ") {
            let filename = line[open + 1..close].to_string();
            let hash = line[close + 4..].trim().to_string();
            if is_hex(&hash) {
                return Some((hash.to_lowercase(), filename));
            }
        }
    }
    // GNU: hex + whitespace (+ optional '*') + filename
    let mut parts = line.splitn(2, |c: char| c == ' ' || c == '\t');
    let hash = parts.next()?.trim();
    let rest = parts.next()?.trim_start_matches([' ', '\t', '*']);
    if is_hex(hash) && !rest.is_empty() {
        return Some((hash.to_lowercase(), rest.to_string()));
    }
    None
}

fn is_hex(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_hexdigit())
}
