//! Format detection (magic bytes first, extension fallback) and split
//! volume resolution.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::error::Result;
use crate::types::ArchiveFormat;

const TAR_MAGIC_OFFSET: u64 = 257;

/// Detect the format of an archive file.
///
/// Magic bytes win over the extension. Gzip/bzip2/xz streams are probed:
/// if the decompressed prefix carries a TAR `ustar` header the result is
/// the corresponding `Tar*` format, otherwise the single-file format.
/// A `.001` split volume is detected from its own magic bytes.
pub fn detect_format(path: &Path) -> ArchiveFormat {
    if let Ok(mut f) = std::fs::File::open(path) {
        let mut head = [0u8; 8];
        let n = f.read(&mut head).unwrap_or(0);
        let head = &head[..n];
        if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") || head.starts_with(b"PK\x07\x08") {
            return ArchiveFormat::Zip;
        }
        if head.starts_with(&[0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C]) {
            return ArchiveFormat::SevenZ;
        }
        if head.starts_with(b"Rar!\x1a\x07") {
            return ArchiveFormat::Rar;
        }
        if head.starts_with(&[0x1F, 0x8B]) {
            return if probe_tar(&mut f, ArchiveFormat::Gz) {
                ArchiveFormat::TarGz
            } else {
                ArchiveFormat::Gz
            };
        }
        if head.starts_with(b"BZh") {
            return if probe_tar(&mut f, ArchiveFormat::Bz2) {
                ArchiveFormat::TarBz2
            } else {
                ArchiveFormat::Bz2
            };
        }
        if head.starts_with(&[0xFD, 0x37, 0x7A, 0x58, 0x5A, 0x00]) {
            return if probe_tar(&mut f, ArchiveFormat::Xz) {
                ArchiveFormat::TarXz
            } else {
                ArchiveFormat::Xz
            };
        }
        // TAR: "ustar" at offset 257.
        if f.seek(SeekFrom::Start(TAR_MAGIC_OFFSET)).is_ok() {
            let mut magic = [0u8; 5];
            if f.read_exact(&mut magic).is_ok() && &magic == b"ustar" {
                return ArchiveFormat::Tar;
            }
        }
        // ISO 9660 / UDF disc image: volume descriptors start at
        // sector 16 (byte 32768) with an identifier at offset 1.
        // `CD001` is ISO 9660; the UDF volume recognition sequence
        // (`BEA01`/`NSR02`/`NSR03`/`TEA01`) also maps to `Iso` so a
        // UDF-only image reports a clear unsupported-UDF error from
        // the ISO backend instead of "unrecognized format". Checked
        // before the ZIP tail scan, whose signature can occur inside
        // file data stored on a disc image.
        if has_disc_volume_descriptor(&mut f) {
            return ArchiveFormat::Iso;
        }
        // Self-extracting ZIP: an executable stub precedes the ZIP data.
        // Detect via the End Of Central Directory record in the file tail.
        if has_zip_eocd(&mut f) {
            return ArchiveFormat::Zip;
        }
    }
    detect_by_extension(path)
}

/// Scan the last 64 KiB + 22 bytes for a ZIP End Of Central Directory
/// signature (`PK\x05\x06`), which also finds SFX archives whose ZIP
/// payload does not start at offset 0.
fn has_zip_eocd(f: &mut std::fs::File) -> bool {
    let len = match f.metadata() {
        Ok(m) => m.len(),
        Err(_) => return false,
    };
    let tail_len = len.min(65_557);
    if f.seek(SeekFrom::Start(len - tail_len)).is_err() {
        return false;
    }
    let mut tail = vec![0u8; tail_len as usize];
    if f.read_exact(&mut tail).is_err() {
        return false;
    }
    tail.windows(4).any(|w| w == b"PK\x05\x06")
}

fn has_disc_volume_descriptor(f: &mut std::fs::File) -> bool {
    if f.seek(SeekFrom::Start(16 * 2048 + 1)).is_err() {
        return false;
    }
    let mut ident = [0u8; 5];
    if f.read_exact(&mut ident).is_err() {
        return false;
    }
    matches!(&ident, b"CD001" | b"BEA01" | b"NSR02" | b"NSR03" | b"TEA01")
}

fn probe_tar(f: &mut std::fs::File, fmt: ArchiveFormat) -> bool {
    if f.seek(SeekFrom::Start(0)).is_err() {
        return false;
    }
    let mut buf = vec![0u8; 1024];
    let read: std::io::Result<usize> = match fmt {
        ArchiveFormat::Gz => {
            let mut dec = flate2::read::GzDecoder::new(&mut *f);
            dec.read(&mut buf)
        }
        ArchiveFormat::Bz2 => {
            let mut dec = bzip2::read::BzDecoder::new(&mut *f);
            dec.read(&mut buf)
        }
        ArchiveFormat::Xz => {
            let mut dec = xz2::read::XzDecoder::new(&mut *f);
            dec.read(&mut buf)
        }
        _ => return false,
    };
    match read {
        Ok(n) if n >= 262 => &buf[257..262] == b"ustar",
        _ => false,
    }
}

fn detect_by_extension(path: &Path) -> ArchiveFormat {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let base = strip_volume_suffix(&name);
    let name = base.as_str();
    if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        ArchiveFormat::TarGz
    } else if name.ends_with(".tar.bz2") || name.ends_with(".tbz2") || name.ends_with(".tbz") {
        ArchiveFormat::TarBz2
    } else if name.ends_with(".tar.xz") || name.ends_with(".txz") {
        ArchiveFormat::TarXz
    } else if name.ends_with(".zip") || name.ends_with(".jar") || name.ends_with(".cbz") || name.ends_with(".apk") {
        ArchiveFormat::Zip
    } else if name.ends_with(".7z") {
        ArchiveFormat::SevenZ
    } else if name.ends_with(".rar") || name.ends_with(".cbr") {
        ArchiveFormat::Rar
    } else if name.ends_with(".tar") {
        ArchiveFormat::Tar
    } else if name.ends_with(".gz") {
        ArchiveFormat::Gz
    } else if name.ends_with(".bz2") {
        ArchiveFormat::Bz2
    } else if name.ends_with(".xz") {
        ArchiveFormat::Xz
    } else if name.ends_with(".iso") {
        ArchiveFormat::Iso
    } else {
        ArchiveFormat::Unknown
    }
}

/// "file.zip.001" -> "file.zip"; "file.zip" -> "file.zip".
pub fn strip_volume_suffix(name: &str) -> String {
    if let Some(idx) = name.rfind('.') {
        let suffix = &name[idx + 1..];
        if suffix.len() == 3 && suffix.chars().all(|c| c.is_ascii_digit()) {
            return name[..idx].to_string();
        }
    }
    name.to_string()
}

/// True when `path` looks like the first volume of a split set
/// (`something.001`), or when a `<path>.001` sibling exists.
pub fn split_volumes(path: &Path) -> Option<Vec<PathBuf>> {
    let name = path.file_name()?.to_string_lossy().to_string();
    let base_name = if name.ends_with(".001") {
        name[..name.len() - 4].to_string()
    } else {
        // Base path given: look for "<name>.001".
        let first = path.with_file_name(format!("{name}.001"));
        if !first.exists() {
            return None;
        }
        name.clone()
    };
    let dir = path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let mut volumes = Vec::new();
    for i in 1..=999u32 {
        let vol = dir.join(format!("{base_name}.{i:03}"));
        if vol.exists() {
            volumes.push(vol);
        } else {
            break;
        }
    }
    if volumes.is_empty() {
        None
    } else {
        Some(volumes)
    }
}

/// A path resolved for reading: either the original file or a temporary
/// concatenation of split volumes (kept alive by the guard file handle).
pub struct ResolvedArchive {
    pub path: PathBuf,
    pub is_split: bool,
    _temp: Option<std::fs::File>,
    temp_path: Option<PathBuf>,
}

impl Drop for ResolvedArchive {
    fn drop(&mut self) {
        if let Some(p) = &self.temp_path {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Resolve `path` for reading. Split sets (`.001`, `.002`, ...) are
/// concatenated into a temp file; anything else is returned as-is.
/// RAR multi-volume sets are left alone (the unrar library follows
/// volumes itself), as are single files.
pub fn resolve_archive(path: &Path) -> Result<ResolvedArchive> {
    if detect_format(path) == ArchiveFormat::Rar {
        return Ok(ResolvedArchive {
            path: path.to_path_buf(),
            is_split: false,
            _temp: None,
            temp_path: None,
        });
    }
    match split_volumes(path) {
        Some(volumes) if volumes.len() > 1 || path.to_string_lossy().ends_with(".001") => {
            let dir = crate::util::make_temp_dir("split")?;
            let joined = dir.join("joined-archive");
            {
                let mut out = std::fs::File::create(&joined)?;
                for vol in &volumes {
                    let mut f = std::fs::File::open(vol)?;
                    std::io::copy(&mut f, &mut out)?;
                }
            }
            let guard = std::fs::File::open(&joined)?;
            Ok(ResolvedArchive {
                path: joined.clone(),
                is_split: true,
                _temp: Some(guard),
                temp_path: Some(joined),
            })
        }
        _ => Ok(ResolvedArchive {
            path: path.to_path_buf(),
            is_split: false,
            _temp: None,
            temp_path: None,
        }),
    }
}
