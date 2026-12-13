// ZipRAR by CJVFX — self-extracting archive stub.
// The .exe is this stub with a ZIP archive appended. It extracts
// the appended archive beside itself (or to the folder given as
// the first argument). Zip-slip safe: entries escaping the
// destination are skipped.
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};

fn sanitize(dest: &Path, name: &str) -> Option<PathBuf> {
    let mut out = dest.to_path_buf();
    for part in Path::new(name).components() {
        match part {
            Component::Normal(c) => out.push(c),
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(out)
}

fn main() {
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("sfx.exe"));
    let dest = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            exe.parent()
                .map(|p| p.join(exe.file_stem().unwrap_or_default()))
                .unwrap_or_default()
        });
    let mut file = match std::fs::File::open(&exe) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("Cannot open self: {}", e);
            std::process::exit(1);
        }
    };
    // Find the ZIP End Of Central Directory from the end.
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let scan = len.min(65_557 + 22);
    let mut tail = vec![0u8; scan as usize];
    if file.seek(SeekFrom::Start(len - scan)).is_err() || file.read_exact(&mut tail).is_err() {
        eprintln!("No archive found in this file.");
        std::process::exit(1);
    }
    let mut eocd = None;
    for i in (0..tail.len().saturating_sub(3)).rev() {
        if &tail[i..i + 4] == b"PK\x05\x06" {
            eocd = Some(i);
            break;
        }
    }
    let eocd = match eocd {
        Some(i) => i,
        None => {
            eprintln!("No archive found in this file.");
            std::process::exit(1);
        }
    };
    let cd_offset = u32::from_le_bytes([
        tail[eocd + 16],
        tail[eocd + 17],
        tail[eocd + 18],
        tail[eocd + 19],
    ]) as u64;
    let zip_start = (len - scan) + (eocd as u64) - cd_offset
        - (u32::from_le_bytes([
            tail[eocd + 12],
            tail[eocd + 13],
            tail[eocd + 14],
            tail[eocd + 15],
        ]) as u64);
    // Extract the appended ZIP into memory slice via a temp file.
    let mut zip_bytes = Vec::new();
    if file.seek(SeekFrom::Start(zip_start)).is_err()
        || file.read_to_end(&mut zip_bytes).is_err()
    {
        eprintln!("Could not read the archive.");
        std::process::exit(1);
    }
    let cursor = std::io::Cursor::new(zip_bytes);
    let mut archive = match zip::ZipArchive::new(cursor) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("Archive is damaged: {}", e);
            std::process::exit(1);
        }
    };
    println!("Extracting to {}", dest.display());
    let mut count = 0usize;
    for i in 0..archive.len() {
        let mut entry = match archive.by_index(i) {
            Ok(e) => e,
            Err(e) => {
                eprintln!("Skipping entry {}: {}", i, e);
                continue;
            }
        };
        let name = entry.name().to_string();
        let Some(out_path) = sanitize(&dest, &name) else {
            eprintln!("Skipping unsafe path: {}", name);
            continue;
        };
        if entry.is_dir() {
            let _ = std::fs::create_dir_all(&out_path);
            continue;
        }
        if let Some(parent) = out_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        match std::fs::File::create(&out_path) {
            Ok(mut out) => {
                if std::io::copy(&mut entry, &mut out).is_ok() {
                    let _ = out.flush();
                    count += 1;
                    println!("  {}", name);
                } else {
                    eprintln!("Failed: {}", name);
                }
            }
            Err(e) => eprintln!("Failed {}: {}", name, e),
        }
    }
    println!("Done: {} files extracted.", count);
}
