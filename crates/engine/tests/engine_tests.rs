//! Integration tests for archiver-engine.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use archiver_engine::*;
use tempfile::TempDir;

fn noop_progress() -> impl FnMut(Progress) -> Control {
    |_p| Control::Continue
}
fn noop_conflict() -> impl FnMut(&Path) -> ConflictDecision {
    |_p| ConflictDecision::Replace
}

fn make_tree(dir: &Path) -> Vec<PathBuf> {
    let root = dir.join("src");
    std::fs::create_dir_all(root.join("sub/deep")).unwrap();
    std::fs::write(root.join("hello.txt"), b"Hello, Archiver!").unwrap();
    std::fs::write(root.join("sub/data.bin"), (0u8..=255).collect::<Vec<_>>()).unwrap();
    std::fs::write(root.join("sub/deep/note.md"), b"# Note\nSome text.\n").unwrap();
    std::fs::write(root.join("empty.txt"), b"").unwrap();
    vec![root]
}

fn extract_opts(dest: &Path) -> ExtractOptions {
    ExtractOptions {
        dest: dest.to_path_buf(),
        conflict: ConflictPolicy::Replace,
        ..Default::default()
    }
}

fn create_zip(sources: &[PathBuf], out: &Path) -> CreateReport {
    let mut p = noop_progress();
    create_archive(sources, out, &CreateOptions::default(), &mut p).unwrap()
}

fn read(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap()
}

// ---------------------------------------------------------------------------
// ZIP roundtrip
// ---------------------------------------------------------------------------

#[test]
fn zip_roundtrip() {
    let tmp = TempDir::new().unwrap();
    let sources = make_tree(tmp.path());
    let out = tmp.path().join("test.zip");
    let report = create_zip(&sources, &out);
    assert_eq!(report.files_added, 4);

    let info = list_archive(&out, None).unwrap();
    assert_eq!(info.format, ArchiveFormat::Zip);
    let paths: Vec<&str> = info.entries.iter().map(|e| e.path.as_str()).collect();
    assert!(paths.contains(&"src/hello.txt"), "paths: {paths:?}");
    assert!(paths.contains(&"src/sub/data.bin"));
    assert!(paths.contains(&"src/empty.txt"));

    let dest = tmp.path().join("out");
    let mut p = noop_progress();
    let mut c = noop_conflict();
    let rep = extract(&out, &extract_opts(&dest), &mut p, &mut c).unwrap();
    assert_eq!(rep.files_extracted, 4);
    assert!(rep.failed.is_empty(), "failures: {:?}", rep.failed);
    assert_eq!(read(&dest.join("src/hello.txt")), b"Hello, Archiver!");
    assert_eq!(read(&dest.join("src/sub/data.bin")), (0u8..=255).collect::<Vec<_>>());
    assert_eq!(read(&dest.join("src/empty.txt")), b"");

    let test = test_archive(&out, None).unwrap();
    assert!(test.ok);
    assert_eq!(test.entries_tested, info.entries.len());
}

#[test]
fn zip_store_level_zero() {
    let tmp = TempDir::new().unwrap();
    let sources = make_tree(tmp.path());
    let out = tmp.path().join("stored.zip");
    let mut p = noop_progress();
    let opts = CreateOptions { level: 0, ..Default::default() };
    create_archive(&sources, &out, &opts, &mut p).unwrap();
    let info = list_archive(&out, None).unwrap();
    assert!(info.entries.iter().filter(|e| !e.is_dir).all(|e| e.method == "Stored"));
}

// ---------------------------------------------------------------------------
// AES password ZIP
// ---------------------------------------------------------------------------

#[test]
fn zip_aes_password_roundtrip_and_wrong_password() {
    let tmp = TempDir::new().unwrap();
    let sources = make_tree(tmp.path());
    let out = tmp.path().join("secret.zip");
    let mut p = noop_progress();
    let opts = CreateOptions {
        password: Some("correct horse".to_string()),
        ..Default::default()
    };
    create_archive(&sources, &out, &opts, &mut p).unwrap();

    // Listing works without a password and marks entries encrypted.
    let info = list_archive(&out, None).unwrap();
    assert!(info.entries.iter().filter(|e| !e.is_dir).all(|e| e.encrypted));

    // Extract without password -> PasswordRequired.
    let dest = tmp.path().join("out1");
    let mut c = noop_conflict();
    let err = extract(&out, &extract_opts(&dest), &mut p, &mut c).unwrap_err();
    assert!(matches!(err, EngineError::PasswordRequired), "got {err:?}");

    // Wrong password -> WrongPassword (distinguishable).
    let dest = tmp.path().join("out2");
    let mut o = extract_opts(&dest);
    o.password = Some("wrong".to_string());
    let err = extract(&out, &o, &mut p, &mut c).unwrap_err();
    assert!(matches!(err, EngineError::WrongPassword), "got {err:?}");
    let err = test_archive(&out, Some("wrong")).unwrap_err();
    assert!(matches!(err, EngineError::WrongPassword), "got {err:?}");

    // Correct password works.
    let dest = tmp.path().join("out3");
    let mut o = extract_opts(&dest);
    o.password = Some("correct horse".to_string());
    let rep = extract(&out, &o, &mut p, &mut c).unwrap();
    assert_eq!(rep.files_extracted, 4);
    assert_eq!(read(&dest.join("src/hello.txt")), b"Hello, Archiver!");
    assert!(test_archive(&out, Some("correct horse")).unwrap().ok);
}

// ---------------------------------------------------------------------------
// Split volumes
// ---------------------------------------------------------------------------

#[test]
fn zip_split_volumes() {
    let tmp = TempDir::new().unwrap();
    let src = tmp.path().join("big.bin");
    // Incompressible-ish data so the archive spans several volumes.
    let mut data = Vec::new();
    let mut state: u64 = 0x12345678;
    for _ in 0..60_000 {
        state ^= state << 13;
        state ^= state >> 7;
        data.push((state % 251) as u8);
    }
    std::fs::write(&src, &data).unwrap();
    let out = tmp.path().join("split.zip");
    let mut p = noop_progress();
    let opts = CreateOptions {
        split_size: Some(16_384),
        verify_after: true,
        ..Default::default()
    };
    let report = create_archive(&[src], &out, &opts, &mut p).unwrap();
    assert!(report.volumes.len() >= 2, "volumes: {:?}", report.volumes);
    assert!(report.verified);
    assert!(!out.exists(), "base file should not exist for split sets");
    assert!(tmp.path().join("split.zip.001").exists());

    // List + extract via the .001 volume.
    let first = &report.volumes[0];
    let info = list_archive(first, None).unwrap();
    assert_eq!(info.entries.len(), 1);
    let dest = tmp.path().join("out");
    let mut c = noop_conflict();
    let rep = extract(first, &extract_opts(&dest), &mut p, &mut c).unwrap();
    assert_eq!(rep.files_extracted, 1);
    assert_eq!(read(&dest.join("big.bin")), data);

    // Also via the base path.
    let dest2 = tmp.path().join("out2");
    let rep = extract(&out, &extract_opts(&dest2), &mut p, &mut c).unwrap();
    assert_eq!(rep.files_extracted, 1);
}

// ---------------------------------------------------------------------------
// Comment
// ---------------------------------------------------------------------------

#[test]
fn zip_comment_set_get() {
    let tmp = TempDir::new().unwrap();
    let sources = make_tree(tmp.path());
    let out = tmp.path().join("c.zip");
    create_zip(&sources, &out);
    assert_eq!(get_comment(&out).unwrap(), None);
    set_comment(&out, "ZipRAR by CJVFX test comment").unwrap();
    assert_eq!(
        get_comment(&out).unwrap().as_deref(),
        Some("ZipRAR by CJVFX test comment")
    );
    let info = list_archive(&out, None).unwrap();
    assert_eq!(info.comment.as_deref(), Some("ZipRAR by CJVFX test comment"));
    // Archive still valid after comment edit.
    assert!(test_archive(&out, None).unwrap().ok);
}

// ---------------------------------------------------------------------------
// 7z
// ---------------------------------------------------------------------------

#[test]
fn sevenz_roundtrip() {
    let tmp = TempDir::new().unwrap();
    let sources = make_tree(tmp.path());
    let out = tmp.path().join("test.7z");
    let mut p = noop_progress();
    let opts = CreateOptions { format: CreateFormat::SevenZ, ..Default::default() };
    let report = create_archive(&sources, &out, &opts, &mut p).unwrap();
    assert_eq!(report.files_added, 4);

    let info = list_archive(&out, None).unwrap();
    assert_eq!(info.format, ArchiveFormat::SevenZ);
    assert!(info.entries.iter().any(|e| e.path == "src/hello.txt"));

    let dest = tmp.path().join("out");
    let mut c = noop_conflict();
    let rep = extract(&out, &extract_opts(&dest), &mut p, &mut c).unwrap();
    assert_eq!(rep.files_extracted, 4);
    assert_eq!(read(&dest.join("src/sub/data.bin")), (0u8..=255).collect::<Vec<_>>());
    assert!(test_archive(&out, None).unwrap().ok);
}

#[test]
fn sevenz_password_roundtrip() {
    let tmp = TempDir::new().unwrap();
    let sources = make_tree(tmp.path());
    let out = tmp.path().join("secret.7z");
    let mut p = noop_progress();
    let opts = CreateOptions {
        format: CreateFormat::SevenZ,
        password: Some("p@ssw0rd".to_string()),
        ..Default::default()
    };
    create_archive(&sources, &out, &opts, &mut p).unwrap();

    // Header is encrypted: listing needs the password.
    let err = list_archive(&out, None).unwrap_err();
    assert!(
        matches!(err, EngineError::PasswordRequired | EngineError::WrongPassword),
        "got {err:?}"
    );
    let err = list_archive(&out, Some("nope")).unwrap_err();
    assert!(matches!(err, EngineError::WrongPassword), "got {err:?}");

    let info = list_archive(&out, Some("p@ssw0rd")).unwrap();
    assert!(info.entries.iter().filter(|e| !e.is_dir).all(|e| e.encrypted));

    let dest = tmp.path().join("out");
    let mut o = extract_opts(&dest);
    o.password = Some("p@ssw0rd".to_string());
    let mut c = noop_conflict();
    let rep = extract(&out, &o, &mut p, &mut c).unwrap();
    assert_eq!(rep.files_extracted, 4);
    assert_eq!(read(&dest.join("src/hello.txt")), b"Hello, Archiver!");
}

// ---------------------------------------------------------------------------
// TAR family (fixtures built with the tar crate directly)
// ---------------------------------------------------------------------------

fn build_tar(tmp: &Path, name: &str, wrap: &str) -> PathBuf {
    let raw = tmp.join("fixture.tar");
    {
        let file = std::fs::File::create(&raw).unwrap();
        let mut builder = tar::Builder::new(file);
        let mut header = tar::Header::new_gnu();
        let content = b"tar hello";
        header.set_size(content.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder.append_data(&mut header, "inner/hello.txt", &content[..]).unwrap();
        let content2 = vec![7u8; 1000];
        let mut header2 = tar::Header::new_gnu();
        header2.set_size(content2.len() as u64);
        header2.set_mode(0o644);
        header2.set_cksum();
        builder.append_data(&mut header2, "inner/data.bin", &content2[..]).unwrap();
        builder.finish().unwrap();
    }
    let tar_bytes = read(&raw);
    let out = tmp.join(name);
    match wrap {
        "gz" => {
            let f = std::fs::File::create(&out).unwrap();
            let mut enc = flate2::write::GzEncoder::new(f, flate2::Compression::default());
            enc.write_all(&tar_bytes).unwrap();
            enc.finish().unwrap();
        }
        "bz2" => {
            let f = std::fs::File::create(&out).unwrap();
            let mut enc = bzip2::write::BzEncoder::new(f, bzip2::Compression::default());
            enc.write_all(&tar_bytes).unwrap();
            enc.finish().unwrap();
        }
        "xz" => {
            let f = std::fs::File::create(&out).unwrap();
            let mut enc = xz2::write::XzEncoder::new(f, 6);
            enc.write_all(&tar_bytes).unwrap();
            enc.finish().unwrap();
        }
        _ => {
            std::fs::copy(&raw, &out).unwrap();
        }
    }
    out
}

#[test]
fn tar_family_extract() {
    let tmp = TempDir::new().unwrap();
    for (name, wrap, fmt) in [
        ("a.tar", "none", ArchiveFormat::Tar),
        ("a.tar.gz", "gz", ArchiveFormat::TarGz),
        ("a.tar.bz2", "bz2", ArchiveFormat::TarBz2),
        ("a.tar.xz", "xz", ArchiveFormat::TarXz),
    ] {
        let path = build_tar(tmp.path(), name, wrap);
        assert_eq!(detect_format(&path), fmt, "detect {name}");
        let info = list_archive(&path, None).unwrap();
        assert_eq!(info.entries.len(), 2, "list {name}");
        let dest = tmp.path().join(format!("out-{name}"));
        let mut p = noop_progress();
        let mut c = noop_conflict();
        let rep = extract(&path, &extract_opts(&dest), &mut p, &mut c).unwrap();
        assert_eq!(rep.files_extracted, 2, "extract {name}");
        assert_eq!(read(&dest.join("inner/hello.txt")), b"tar hello");
        assert_eq!(read(&dest.join("inner/data.bin")), vec![7u8; 1000]);
        assert!(test_archive(&path, None).unwrap().ok, "test {name}");
    }
}

#[test]
fn single_file_gz() {
    let tmp = TempDir::new().unwrap();
    let out = tmp.path().join("notes.txt.gz");
    {
        let f = std::fs::File::create(&out).unwrap();
        let mut enc = flate2::write::GzEncoder::new(f, flate2::Compression::default());
        enc.write_all(b"single file content").unwrap();
        enc.finish().unwrap();
    }
    assert_eq!(detect_format(&out), ArchiveFormat::Gz);
    let info = list_archive(&out, None).unwrap();
    assert_eq!(info.entries.len(), 1);
    assert_eq!(info.entries[0].path, "notes.txt");
    let dest = tmp.path().join("out");
    let mut p = noop_progress();
    let mut c = noop_conflict();
    extract(&out, &extract_opts(&dest), &mut p, &mut c).unwrap();
    assert_eq!(read(&dest.join("notes.txt")), b"single file content");
}

// ---------------------------------------------------------------------------
// RAR error handling (no RAR writer exists; fixture limitation documented)
// ---------------------------------------------------------------------------

#[test]
fn rar_fake_file_errors_cleanly() {
    let tmp = TempDir::new().unwrap();
    let fake = tmp.path().join("fake.rar");
    std::fs::write(&fake, b"this is not a rar archive at all").unwrap();
    // Magic bytes say Unknown; extension fallback says Rar. Listing must
    // return a clean error, never panic.
    let result = list_archive(&fake, None);
    assert!(result.is_err(), "expected error, got {result:?}");
    let dest = tmp.path().join("out");
    let mut p = noop_progress();
    let mut c = noop_conflict();
    assert!(extract(&fake, &extract_opts(&dest), &mut p, &mut c).is_err());
}

#[test]
fn rar_delete_entries_unsupported() {
    let tmp = TempDir::new().unwrap();
    let fake = tmp.path().join("fake.rar");
    std::fs::write(&fake, b"Rar!\x1a\x07\x01\x00garbage").unwrap();
    let err = delete_entries(&fake, &["x.txt".to_string()], None).unwrap_err();
    assert!(matches!(err, EngineError::Unsupported(_)), "got {err:?}");
}

// ---------------------------------------------------------------------------
// Rescue + repair + low-space
// ---------------------------------------------------------------------------

fn make_zip_of_files(dir: &Path, files: &[(&str, &[u8])]) -> PathBuf {
    let src = dir.join("files");
    std::fs::create_dir_all(&src).unwrap();
    let mut sources = Vec::new();
    for (name, content) in files {
        let p = src.join(name);
        std::fs::write(&p, content).unwrap();
        sources.push(p);
    }
    let out = dir.join("archive.zip");
    create_zip(&sources, &out);
    out
}

#[test]
fn rescue_truncated_zip() {
    let tmp = TempDir::new().unwrap();
    let zip = make_zip_of_files(
        tmp.path(),
        &[
            ("a.txt", b"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
            ("b.txt", b"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"),
            ("c.txt", b"cccccccccccccccccccccccccccccccc"),
        ],
    );
    let full = read(&zip);
    // Truncate in the middle: central directory gone, last entry cut.
    let cut = full.len() * 2 / 5;
    std::fs::write(&zip, &full[..cut]).unwrap();

    let dest = tmp.path().join("out");
    let mut o = extract_opts(&dest);
    o.rescue = true;
    let mut p = noop_progress();
    let mut c = noop_conflict();
    let rep = extract(&zip, &o, &mut p, &mut c).unwrap();
    assert!(rep.rescue_used);
    assert!(rep.files_extracted >= 1, "report: {rep:?}");
    assert_eq!(read(&dest.join("a.txt")), b"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
}

#[test]
fn rescue_bad_crc_entry_others_extracted() {
    let tmp = TempDir::new().unwrap();
    let zip = make_zip_of_files(
        tmp.path(),
        &[
            ("good1.txt", b"good one content here"),
            ("bad.txt", b"this entry will be corrupted"),
            ("good2.txt", b"good two content here"),
        ],
    );
    // Corrupt one byte of bad.txt's compressed data. Find its local header
    // and flip a byte inside the deflate stream; rescue CRC check must
    // catch it while the other entries still extract. To make the flip
    // deterministic, corrupt the stored CRC in the local header instead:
    // rescue compares computed CRC against it.
    let mut data = read(&zip);
    let name_pos = find_subslice(&data, b"bad.txt").unwrap();
    // Local header starts 30 bytes before the name; CRC is at +14.
    let header_start = name_pos - 30;
    data[header_start + 14] ^= 0xFF;
    // Strip the central directory so rescue mode is what runs.
    let cd_start = find_subslice(&data, b"PK\x01\x02").unwrap();
    data.truncate(cd_start);
    std::fs::write(&zip, &data).unwrap();

    let dest = tmp.path().join("out");
    let mut o = extract_opts(&dest);
    o.rescue = true;
    let mut p = noop_progress();
    let mut c = noop_conflict();
    let rep = extract(&zip, &o, &mut p, &mut c).unwrap();
    assert_eq!(rep.files_extracted, 2, "report: {rep:?}");
    assert_eq!(rep.failed.len(), 1);
    assert_eq!(rep.failed[0].0, "bad.txt");
    assert_eq!(read(&dest.join("good1.txt")), b"good one content here");
    assert_eq!(read(&dest.join("good2.txt")), b"good two content here");
    assert!(!dest.join("bad.txt").exists());
}

#[test]
fn repair_zip_cd_stripped() {
    let tmp = TempDir::new().unwrap();
    let zip = make_zip_of_files(
        tmp.path(),
        &[("x.txt", b"xxxxx"), ("y.txt", b"yyyyyyyy")],
    );
    let mut data = read(&zip);
    let cd_start = find_subslice(&data, b"PK\x01\x02").unwrap();
    data.truncate(cd_start);
    std::fs::write(&zip, &data).unwrap();

    let repaired = tmp.path().join("repaired.zip");
    let report = repair_zip(&zip, &repaired).unwrap();
    assert_eq!(report.entries_recovered, 2, "report: {report:?}");
    assert!(report.entries_failed.is_empty());
    let info = list_archive(&repaired, None).unwrap();
    assert_eq!(info.entries.len(), 2);
    assert!(test_archive(&repaired, None).unwrap().ok);
}

#[test]
fn low_space_extract_consumes_zip() {
    let tmp = TempDir::new().unwrap();
    let files: Vec<(String, Vec<u8>)> = (0..5)
        .map(|i| (format!("f{i}.txt"), vec![b'a' + i as u8; 5000]))
        .collect();
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(n, c)| (n.as_str(), c.as_slice())).collect();
    let zip = make_zip_of_files(tmp.path(), &refs);
    let original_len = std::fs::metadata(&zip).unwrap().len();

    let dest = tmp.path().join("out");
    let mut o = extract_opts(&dest);
    o.low_space = true;
    o.keep_zip = false;
    let mut p = noop_progress();
    let mut c = noop_conflict();
    let rep = extract(&zip, &o, &mut p, &mut c).unwrap();
    assert_eq!(rep.files_extracted, 5, "report: {rep:?}");
    assert!(rep.failed.is_empty());
    assert!(rep.space_saved_bytes > 0);
    assert!(rep.space_saved_bytes <= original_len);
    for (name, content) in &files {
        assert_eq!(&read(&dest.join(name)), content);
    }
    // Fully consumed: archive removed.
    assert!(!zip.exists(), "low-space should consume the archive");
    assert!(rep.source_deleted);
}

#[test]
fn low_space_keep_zip_leaves_archive() {
    let tmp = TempDir::new().unwrap();
    let zip = make_zip_of_files(tmp.path(), &[("a.txt", b"hello"), ("b.txt", b"world")]);
    let before = read(&zip);
    let dest = tmp.path().join("out");
    let mut o = extract_opts(&dest);
    o.low_space = true;
    o.keep_zip = true;
    let mut p = noop_progress();
    let mut c = noop_conflict();
    let rep = extract(&zip, &o, &mut p, &mut c).unwrap();
    assert_eq!(rep.files_extracted, 2);
    assert_eq!(rep.space_saved_bytes, 0);
    assert_eq!(read(&zip), before, "keep_zip must leave the archive untouched");
}

#[test]
fn low_space_failure_stops_without_truncating_past_failure() {
    let tmp = TempDir::new().unwrap();
    // Five stored (level 0) files so corruption is surgical: flip a byte
    // in the middle file's data -> its CRC check fails.
    let src = tmp.path().join("files");
    std::fs::create_dir_all(&src).unwrap();
    let mut sources = Vec::new();
    for i in 0..5 {
        let p = src.join(format!("f{i}.txt"));
        std::fs::write(&p, vec![b'A' + i as u8; 2000]).unwrap();
        sources.push(p);
    }
    let zip = tmp.path().join("archive.zip");
    let mut p = noop_progress();
    let opts = CreateOptions { level: 0, ..Default::default() };
    create_archive(&sources, &zip, &opts, &mut p).unwrap();

    // Corrupt f2's stored data (find its name, data follows header+extra).
    let mut data = read(&zip);
    let name_pos = find_subslice(&data, b"f2.txt").unwrap();
    let header_start = name_pos - 30;
    let extra_len = u16::from_le_bytes([data[header_start + 28], data[header_start + 29]]) as usize;
    let data_start = name_pos + 6 + extra_len;
    data[data_start + 100] ^= 0xFF;
    std::fs::write(&zip, &data).unwrap();
    let corrupted_len = data.len() as u64;

    let dest = tmp.path().join("out");
    let mut o = extract_opts(&dest);
    o.low_space = true;
    o.keep_zip = false;
    let mut c = noop_conflict();
    let rep = extract(&zip, &o, &mut p, &mut c).unwrap();
    // Reverse order: f4, f3 extract + truncate; f2 fails -> stop.
    assert!(rep.stopped_early, "report: {rep:?}");
    assert_eq!(rep.files_extracted, 2, "report: {rep:?}");
    assert_eq!(rep.failed.len(), 1);
    assert_eq!(rep.failed[0].0, "f2.txt");
    assert_eq!(read(&dest.join("f4.txt")), vec![b'E'; 2000]);
    assert_eq!(read(&dest.join("f3.txt")), vec![b'D'; 2000]);
    assert!(!dest.join("f2.txt").exists());
    assert!(!dest.join("f1.txt").exists(), "extraction must stop at the failure");
    assert!(!dest.join("f0.txt").exists());

    // The archive was truncated only past f3/f4: it shrank, but f2's
    // header offset is still inside the remaining prefix.
    let remaining_len = std::fs::metadata(&zip).unwrap().len();
    assert!(remaining_len < corrupted_len, "some truncation should have happened");
    assert!(
        remaining_len > header_start as u64,
        "must not truncate past the failed entry (remaining {remaining_len}, f2 header {header_start})"
    );

    // Remaining prefix is rescue-readable: f0/f1 still extractable.
    let dest2 = tmp.path().join("out2");
    let mut o2 = extract_opts(&dest2);
    o2.rescue = true;
    let rep2 = extract(&zip, &o2, &mut p, &mut c).unwrap();
    assert_eq!(read(&dest2.join("f0.txt")), vec![b'A'; 2000]);
    assert_eq!(read(&dest2.join("f1.txt")), vec![b'B'; 2000]);
    assert!(rep2.failed.iter().any(|(n, _)| n == "f2.txt"), "f2 stays corrupt: {rep2:?}");
}

#[test]
fn low_space_non_zip_falls_back() {
    let tmp = TempDir::new().unwrap();
    let sources = make_tree(tmp.path());
    let out = tmp.path().join("a.7z");
    let mut p = noop_progress();
    let opts = CreateOptions { format: CreateFormat::SevenZ, ..Default::default() };
    create_archive(&sources, &out, &opts, &mut p).unwrap();
    let dest = tmp.path().join("out");
    let mut o = extract_opts(&dest);
    o.low_space = true;
    o.keep_zip = false;
    let mut c = noop_conflict();
    let rep = extract(&out, &o, &mut p, &mut c).unwrap();
    assert!(rep.low_space_fallback);
    assert_eq!(rep.files_extracted, 4);
    assert!(out.exists(), "fallback must not touch the source");
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

// ---------------------------------------------------------------------------
// Zip-slip
// ---------------------------------------------------------------------------

#[test]
fn zip_slip_protection() {
    let tmp = TempDir::new().unwrap();
    let zip_path = tmp.path().join("evil.zip");
    {
        let file = std::fs::File::create(&zip_path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        writer.start_file("../evil.txt", opts).unwrap();
        writer.write_all(b"evil").unwrap();
        writer.start_file("/abs/path.txt", opts).unwrap();
        writer.write_all(b"abs").unwrap();
        writer.start_file("a/../../escape.txt", opts).unwrap();
        writer.write_all(b"escape").unwrap();
        writer.start_file("C:\\windows\\evil2.txt", opts).unwrap();
        writer.write_all(b"evil2").unwrap();
        writer.start_file("good/ok.txt", opts).unwrap();
        writer.write_all(b"ok").unwrap();
        writer.finish().unwrap();
    }
    let dest = tmp.path().join("dest");
    let mut p = noop_progress();
    let mut c = noop_conflict();
    let rep = extract(&zip_path, &extract_opts(&dest), &mut p, &mut c).unwrap();
    assert_eq!(rep.files_extracted, 5, "report: {rep:?}");
    // Nothing outside dest.
    assert!(!tmp.path().join("evil.txt").exists());
    assert!(!tmp.path().join("escape.txt").exists());
    assert!(!Path::new("/abs/path.txt").exists());
    // Sanitized locations inside dest.
    assert_eq!(read(&dest.join("evil.txt")), b"evil");
    assert_eq!(read(&dest.join("abs/path.txt")), b"abs");
    assert_eq!(read(&dest.join("escape.txt")), b"escape");
    assert_eq!(read(&dest.join("windows/evil2.txt")), b"evil2");
    assert_eq!(read(&dest.join("good/ok.txt")), b"ok");
}

// ---------------------------------------------------------------------------
// Conflict policies
// ---------------------------------------------------------------------------

#[test]
fn conflict_policies() {
    let tmp = TempDir::new().unwrap();
    let zip = make_zip_of_files(tmp.path(), &[("a.txt", b"new content")]);
    let mut p = noop_progress();

    // Replace
    let dest = tmp.path().join("d1");
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("a.txt"), b"old").unwrap();
    let mut c = noop_conflict();
    extract(&zip, &extract_opts(&dest), &mut p, &mut c).unwrap();
    assert_eq!(read(&dest.join("a.txt")), b"new content");

    // Skip
    let dest = tmp.path().join("d2");
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("a.txt"), b"old").unwrap();
    let mut o = extract_opts(&dest);
    o.conflict = ConflictPolicy::Skip;
    let rep = extract(&zip, &o, &mut p, &mut c).unwrap();
    assert_eq!(rep.skipped, 1);
    assert_eq!(read(&dest.join("a.txt")), b"old");

    // Rename
    let dest = tmp.path().join("d3");
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("a.txt"), b"old").unwrap();
    let mut o = extract_opts(&dest);
    o.conflict = ConflictPolicy::Rename;
    extract(&zip, &o, &mut p, &mut c).unwrap();
    assert_eq!(read(&dest.join("a.txt")), b"old");
    assert_eq!(read(&dest.join("a (1).txt")), b"new content");

    // Ask -> RenameAll decision via callback.
    let dest = tmp.path().join("d4");
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("a.txt"), b"old").unwrap();
    let mut o = extract_opts(&dest);
    o.conflict = ConflictPolicy::Ask;
    let mut ask = |_path: &Path| ConflictDecision::RenameAll;
    extract(&zip, &o, &mut p, &mut ask).unwrap();
    assert_eq!(read(&dest.join("a (1).txt")), b"new content");
}

// ---------------------------------------------------------------------------
// Checksums
// ---------------------------------------------------------------------------

#[test]
fn checksum_verify_good_and_tampered() {
    let tmp = TempDir::new().unwrap();
    let f1 = tmp.path().join("one.txt");
    let f2 = tmp.path().join("two.txt");
    std::fs::write(&f1, b"first file").unwrap();
    std::fs::write(&f2, b"second file").unwrap();
    let h1 = checksum_file(&f1, ChecksumAlgo::Sha256).unwrap();
    let h2 = checksum_file(&f2, ChecksumAlgo::Sha256).unwrap();
    let sums = tmp.path().join("SHA256SUMS");
    std::fs::write(&sums, format!("{h1}  one.txt\n{h2} *two.txt\n")).unwrap();

    let results = verify_checksum_file(&sums).unwrap();
    assert_eq!(results.len(), 2);
    assert!(results.iter().all(|(_, ok, _)| *ok), "{results:?}");

    // Tamper with one file.
    std::fs::write(&f2, b"tampered!").unwrap();
    let results = verify_checksum_file(&sums).unwrap();
    let bad: Vec<_> = results.iter().filter(|(_, ok, _)| !ok).collect();
    assert_eq!(bad.len(), 1);
    assert!(bad[0].0.ends_with("two.txt"));

    // MD5 too.
    let m1 = checksum_file(&f1, ChecksumAlgo::Md5).unwrap();
    let md5s = tmp.path().join("sums.md5");
    std::fs::write(&md5s, format!("{m1}  one.txt\n")).unwrap();
    let results = verify_checksum_file(&md5s).unwrap();
    assert!(results[0].1);
}

// ---------------------------------------------------------------------------
// Dupe rule
// ---------------------------------------------------------------------------

#[test]
fn dupe_rule_exact() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("photos");
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    // True duplicates: same name/variant + same content.
    std::fs::write(dir.join("photo.jpg"), b"JPEGDATA-1").unwrap();
    std::fs::write(dir.join("photo (1).jpg"), b"JPEGDATA-1").unwrap();
    std::fs::write(dir.join("photo (3).jpg"), b"JPEGDATA-1").unwrap();
    std::fs::write(dir.join("sub/photo.jpg"), b"JPEGDATA-1").unwrap();
    // Same name, different content -> NOT a removal group.
    std::fs::write(dir.join("report.txt"), b"version one").unwrap();
    std::fs::write(dir.join("sub/report.txt"), b"version two - different").unwrap();
    // Same content, different name -> informational only.
    std::fs::write(dir.join("copy-of-photo.jpg"), b"JPEGDATA-1").unwrap();
    // " - Copy" variant.
    std::fs::write(dir.join("notes.txt"), b"notes body").unwrap();
    std::fs::write(dir.join("notes - Copy.txt"), b"notes body").unwrap();

    let mut p = noop_progress();
    let report = dupe_scan(&[dir.clone()], &mut p).unwrap();

    // photo group: 4 files, keeper = highest variant (photo (3).jpg).
    let photo_group = report
        .groups
        .iter()
        .find(|g| g.normalized_name == "photo.jpg")
        .expect("photo dupe group");
    assert_eq!(photo_group.files.len(), 4, "group: {photo_group:?}");
    assert!(photo_group.keeper.ends_with("photo (3).jpg"), "keeper: {:?}", photo_group.keeper);
    assert_eq!(photo_group.suggested_clean_name, "photo.jpg");

    // notes group via " - Copy" normalization.
    let notes_group = report
        .groups
        .iter()
        .find(|g| g.normalized_name == "notes.txt")
        .expect("notes dupe group");
    assert_eq!(notes_group.files.len(), 2);

    // report.txt must NOT be a removal group.
    assert!(
        report.groups.iter().all(|g| g.normalized_name != "report.txt"),
        "same-name-different-content must never be grouped: {:?}",
        report.groups
    );
    let sndc = report
        .same_name_different_content
        .iter()
        .find(|s| s.normalized_name == "report.txt")
        .expect("same-name-different-content entry");
    assert_eq!(sndc.contents.len(), 2);

    // copy-of-photo.jpg: same content different name -> informational.
    assert!(report.groups.iter().all(|g| g.normalized_name != "copy-of-photo.jpg"));
    let scdn = report
        .same_content_different_name
        .iter()
        .find(|s| s.files.iter().any(|f| f.name == "copy-of-photo.jpg"))
        .expect("same-content-different-name entry");
    assert!(scdn.files.len() >= 2);

    assert!(report.reclaimable_bytes > 0);
    // Report-only: nothing was deleted.
    assert!(dir.join("photo (1).jpg").exists());
}

#[test]
fn dupe_similar_photos_review_only() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("imgs");
    std::fs::create_dir_all(&dir).unwrap();
    // Two similar (not identical) PNGs: gradient vs slightly brighter gradient.
    let make_png = |path: &Path, offset: u8| {
        let mut img = image::GrayImage::new(32, 32);
        for (x, y, px) in img.enumerate_pixels_mut() {
            let v = ((x * 4 + y * 2) as u16 + offset as u16).min(255) as u8;
            *px = image::Luma([v]);
        }
        img.save(path).unwrap();
    };
    make_png(&dir.join("img_a.png"), 0);
    make_png(&dir.join("img_b.png"), 5);
    // A very different image.
    let mut img = image::GrayImage::new(32, 32);
    for (x, _y, px) in img.enumerate_pixels_mut() {
        *px = image::Luma([if x % 2 == 0 { 0 } else { 255 }]);
    }
    img.save(dir.join("img_c.png")).unwrap();

    let mut p = noop_progress();
    let report = dupe_scan(&[dir], &mut p).unwrap();
    assert!(
        report.similar_photos.iter().any(|pair| {
            (pair.a.ends_with("img_a.png") && pair.b.ends_with("img_b.png"))
                || (pair.a.ends_with("img_b.png") && pair.b.ends_with("img_a.png"))
        }),
        "expected a~b similar pair: {:?}",
        report.similar_photos
    );
    // Similar photos are never in removal groups.
    assert!(report.groups.is_empty(), "groups: {:?}", report.groups);
}

// ---------------------------------------------------------------------------
// Convert / nested / resume / smart / delete entries
// ---------------------------------------------------------------------------

#[test]
fn convert_zip_7z_zip_roundtrip() {
    let tmp = TempDir::new().unwrap();
    let sources = make_tree(tmp.path());
    let zip = tmp.path().join("a.zip");
    create_zip(&sources, &zip);
    set_comment(&zip, "keep me").unwrap();

    let mut p = noop_progress();
    let seven = tmp.path().join("a.7z");
    convert_archive(&zip, CreateFormat::SevenZ, &seven, None, None, &mut p).unwrap();
    let zip2 = tmp.path().join("b.zip");
    convert_archive(&seven, CreateFormat::Zip, &zip2, None, None, &mut p).unwrap();

    let dest = tmp.path().join("out");
    let mut c = noop_conflict();
    let rep = extract(&zip2, &extract_opts(&dest), &mut p, &mut c).unwrap();
    assert_eq!(rep.files_extracted, 4);
    assert_eq!(read(&dest.join("src/hello.txt")), b"Hello, Archiver!");
}

#[test]
fn nested_archive_entry() {
    let tmp = TempDir::new().unwrap();
    let inner_src = make_tree(tmp.path());
    let inner = tmp.path().join("inner.zip");
    create_zip(&inner_src, &inner);
    let outer = tmp.path().join("outer.zip");
    create_zip(&[inner], &outer);

    let temp_file = extract_entry_to_temp(&outer, "inner.zip", None).unwrap();
    let info = list_archive(&temp_file, None).unwrap();
    assert!(info.entries.iter().any(|e| e.path == "src/hello.txt"));

    let bytes = read_entry_bytes(&outer, "inner.zip", None, 4).unwrap();
    assert_eq!(bytes.len(), 4, "max_bytes caps the read");
    assert_eq!(&bytes[..2], b"PK");
}

#[test]
fn resume_skips_done_entries() {
    let tmp = TempDir::new().unwrap();
    let zip = make_zip_of_files(
        tmp.path(),
        &[("a.txt", b"aaa"), ("b.txt", b"bbb"), ("c.txt", b"ccc")],
    );
    let dest = tmp.path().join("out");
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("a.txt"), b"aaa").unwrap();

    let state = JobState {
        archive: zip.clone(),
        dest: dest.clone(),
        done_entries: vec!["a.txt".to_string()],
        started: 0,
    };
    // JobState save/load roundtrip.
    let state_path = JobState::default_path(&dest);
    state.save(&state_path).unwrap();
    let loaded = JobState::load(&state_path).unwrap();
    assert!(loaded.is_done("a.txt"));

    let mut o = extract_opts(&dest);
    o.resume_from = Some(loaded);
    o.job_state_path = Some(state_path.clone());
    let mut p = noop_progress();
    let mut c = noop_conflict();
    let rep = extract(&zip, &o, &mut p, &mut c).unwrap();
    assert_eq!(rep.files_extracted, 2, "report: {rep:?}");
    assert_eq!(rep.skipped, 1);
    assert_eq!(read(&dest.join("b.txt")), b"bbb");
    // State file was updated with all entries.
    let after = JobState::load(&state_path).unwrap();
    assert_eq!(after.done_entries.len(), 3);
}

#[test]
fn smart_extract_flattens_double_nesting() {
    let tmp = TempDir::new().unwrap();
    // Archive "mydir.zip" containing a single root folder "mydir/".
    let root = tmp.path().join("mydir");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("file.txt"), b"content").unwrap();
    let zip = tmp.path().join("mydir.zip");
    create_zip(&[root], &zip);

    // Smart: dest is the auto-chosen "mydir" folder -> no mydir/mydir.
    let dest = tmp.path().join("extracted/mydir");
    let mut o = extract_opts(&dest);
    o.smart_extract = true;
    let mut p = noop_progress();
    let mut c = noop_conflict();
    extract(&zip, &o, &mut p, &mut c).unwrap();
    assert_eq!(read(&dest.join("file.txt")), b"content");
    assert!(!dest.join("mydir/file.txt").exists());

    // Non-smart: nesting preserved.
    let dest2 = tmp.path().join("plain/mydir");
    extract(&zip, &extract_opts(&dest2), &mut p, &mut c).unwrap();
    assert_eq!(read(&dest2.join("mydir/file.txt")), b"content");

    // Smart with a differently-named dest: no flattening.
    let dest3 = tmp.path().join("elsewhere");
    let mut o3 = extract_opts(&dest3);
    o3.smart_extract = true;
    extract(&zip, &o3, &mut p, &mut c).unwrap();
    assert_eq!(read(&dest3.join("mydir/file.txt")), b"content");
}

#[test]
fn delete_entries_rebuilds_and_tests() {
    let tmp = TempDir::new().unwrap();
    let zip = make_zip_of_files(
        tmp.path(),
        &[("keep.txt", b"keep me"), ("drop.txt", b"drop me"), ("also.txt", b"also keep")],
    );
    set_comment(&zip, "survives").unwrap();
    delete_entries(&zip, &["drop.txt".to_string()], None).unwrap();
    let info = list_archive(&zip, None).unwrap();
    let paths: Vec<&str> = info.entries.iter().map(|e| e.path.as_str()).collect();
    assert_eq!(paths.len(), 2);
    assert!(!paths.contains(&"drop.txt"));
    assert_eq!(info.comment.as_deref(), Some("survives"));
    assert!(test_archive(&zip, None).unwrap().ok);

    // 7z delete too.
    let seven = tmp.path().join("a.7z");
    let mut p = noop_progress();
    convert_archive(&zip, CreateFormat::SevenZ, &seven, None, None, &mut p).unwrap();
    delete_entries(&seven, &["also.txt".to_string()], None).unwrap();
    let info = list_archive(&seven, None).unwrap();
    assert_eq!(info.entries.iter().filter(|e| !e.is_dir).count(), 1);
}

// ---------------------------------------------------------------------------
// Edge cases
// ---------------------------------------------------------------------------

#[test]
fn empty_archive_and_zero_byte_file() {
    let tmp = TempDir::new().unwrap();
    // Valid empty ZIP.
    let empty_zip = tmp.path().join("empty.zip");
    {
        let f = std::fs::File::create(&empty_zip).unwrap();
        let writer = zip::ZipWriter::new(f);
        writer.finish().unwrap();
    }
    let info = list_archive(&empty_zip, None).unwrap();
    assert!(info.entries.is_empty());
    let dest = tmp.path().join("out");
    let mut p = noop_progress();
    let mut c = noop_conflict();
    let rep = extract(&empty_zip, &extract_opts(&dest), &mut p, &mut c).unwrap();
    assert_eq!(rep.files_extracted, 0);

    // 0-byte file: clean error, no panic.
    let zero = tmp.path().join("zero.zip");
    std::fs::write(&zero, b"").unwrap();
    assert!(list_archive(&zero, None).is_err());

    // 0-byte file inside an archive.
    let zip = make_zip_of_files(tmp.path(), &[("zero.bin", b"")]);
    let info = list_archive(&zip, None).unwrap();
    assert_eq!(info.entries[0].size, 0);
    let dest2 = tmp.path().join("out2");
    extract(&zip, &extract_opts(&dest2), &mut p, &mut c).unwrap();
    assert_eq!(read(&dest2.join("zero.bin")), b"");
}

#[test]
fn unicode_and_long_paths() {
    let tmp = TempDir::new().unwrap();
    let src = tmp.path().join("src");
    std::fs::create_dir_all(&src).unwrap();
    let unicode_name = "Pagsusulit_ñ.txt";
    std::fs::write(src.join(unicode_name), "Kumusta, mundo!".as_bytes()).unwrap();
    // Long nested path (200+ chars).
    let mut deep = src.clone();
    for i in 0..12 {
        deep = deep.join(format!("level-{i:02}-abcdefghij"));
    }
    std::fs::create_dir_all(&deep).unwrap();
    std::fs::write(deep.join("deep.txt"), b"deep content").unwrap();

    let zip = tmp.path().join("u.zip");
    create_zip(&[src], &zip);
    let info = list_archive(&zip, None).unwrap();
    assert!(info.entries.iter().any(|e| e.path.ends_with(unicode_name)), "entries: {:?}", info.entries);
    let dest = tmp.path().join("out");
    let mut p = noop_progress();
    let mut c = noop_conflict();
    let rep = extract(&zip, &extract_opts(&dest), &mut p, &mut c).unwrap();
    assert!(rep.failed.is_empty(), "{:?}", rep.failed);
    assert_eq!(read(&dest.join("src").join(unicode_name)), "Kumusta, mundo!".as_bytes());
    let deep_out = info
        .entries
        .iter()
        .find(|e| e.path.ends_with("deep.txt"))
        .unwrap();
    assert!(deep_out.path.len() > 200, "path len {}", deep_out.path.len());
    assert_eq!(read(&dest.join(&deep_out.path)), b"deep content");
}

#[test]
fn selection_extracts_subset() {
    let tmp = TempDir::new().unwrap();
    let sources = make_tree(tmp.path());
    let zip = tmp.path().join("s.zip");
    create_zip(&sources, &zip);
    let dest = tmp.path().join("out");
    let mut o = extract_opts(&dest);
    o.selection = Some(vec!["src/sub".to_string()]);
    let mut p = noop_progress();
    let mut c = noop_conflict();
    let rep = extract(&zip, &o, &mut p, &mut c).unwrap();
    assert_eq!(rep.files_extracted, 2, "folder selection includes children: {rep:?}");
    assert!(dest.join("src/sub/data.bin").exists());
    assert!(!dest.join("src/hello.txt").exists());
}

#[test]
fn progress_and_cancel() {
    let tmp = TempDir::new().unwrap();
    let zip = make_zip_of_files(tmp.path(), &[("a.txt", &vec![b'x'; 100_000])]);
    let dest = tmp.path().join("out");
    let mut calls = 0usize;
    let mut cancel_cb = |_p: Progress| {
        calls += 1;
        Control::Cancel
    };
    let mut c = noop_conflict();
    let err = extract(&zip, &extract_opts(&dest), &mut cancel_cb, &mut c).unwrap_err();
    assert!(matches!(err, EngineError::Cancelled));
    assert!(calls >= 1);
}

// ---------------------------------------------------------------------------
// Game pack / search / export / benchmark / manifest
// ---------------------------------------------------------------------------

#[test]
fn game_pack_roundtrip_with_verification() {
    let tmp = TempDir::new().unwrap();
    let game = tmp.path().join("MyGame");
    std::fs::create_dir_all(game.join("data")).unwrap();
    std::fs::write(game.join("game.exe"), b"fake exe bytes").unwrap();
    std::fs::write(game.join("data/level1.dat"), b"level data").unwrap();
    let saves = tmp.path().join("Saves");
    std::fs::create_dir_all(&saves).unwrap();
    std::fs::write(saves.join("slot1.sav"), b"save data 1").unwrap();

    let pack = tmp.path().join("mygame.zip");
    let mut p = noop_progress();
    let opts = CreateOptions::default();
    game_pack_create(&game, &[saves], &pack, &opts, &mut p).unwrap();

    let manifest = game_pack_manifest(&pack, None).unwrap();
    assert_eq!(manifest.files.len(), 3);
    assert!(manifest.files.iter().any(|f| f.root == "game"));
    assert!(manifest.files.iter().any(|f| f.root == "saves/Saves"));

    let target_game = tmp.path().join("restored/MyGame");
    let target_saves = tmp.path().join("restored/saves");
    let mut c = noop_conflict();
    let rep = game_pack_restore(&pack, &target_game, &target_saves, None, &mut c, &mut p).unwrap();
    assert_eq!(rep.files_restored, 3);
    assert_eq!(rep.verified, 3);
    assert!(rep.failed.is_empty(), "{:?}", rep.failed);
    assert_eq!(read(&target_game.join("game.exe")), b"fake exe bytes");
    assert_eq!(read(&target_saves.join("Saves/slot1.sav")), b"save data 1");

    // Conflict callback fires on restore over existing files.
    let mut asked = 0usize;
    let mut ask = |_path: &Path| {
        asked += 1;
        ConflictDecision::SkipAll
    };
    let rep2 = game_pack_restore(&pack, &target_game, &target_saves, None, &mut ask, &mut p).unwrap();
    assert!(asked >= 1);
    assert_eq!(rep2.skipped, 3);
}

#[test]
fn search_and_export_and_benchmark() {
    let tmp = TempDir::new().unwrap();
    let sources = make_tree(tmp.path());
    let zip = tmp.path().join("s.zip");
    create_zip(&sources, &zip);
    let hits = search_in_archives(&[zip.clone()], "HELLO");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].entry, "src/hello.txt");
    let hits = search_in_archives(&[zip.clone()], "sub/");
    assert_eq!(hits.len(), 3, "hits: {hits:?}");

    let info = list_archive(&zip, None).unwrap();
    let csv = export_file_list(&info, ListFormat::Csv);
    assert!(csv.starts_with("path,size,packed_size"));
    assert!(csv.contains("src/hello.txt"));
    let text = export_file_list(&info, ListFormat::Text);
    assert!(text.contains("src/hello.txt"));

    let bench = benchmark();
    assert!(bench.compress_mbps > 0.0);
    assert!(bench.decompress_mbps > 0.0);
}

#[test]
fn create_manifest_sidecar_and_verify() {
    let tmp = TempDir::new().unwrap();
    let sources = make_tree(tmp.path());
    let out = tmp.path().join("m.zip");
    let mut p = noop_progress();
    let opts = CreateOptions {
        verify_after: true,
        manifest_sidecar: true,
        ..Default::default()
    };
    let report = create_archive(&sources, &out, &opts, &mut p).unwrap();
    assert!(report.verified);
    let manifest_path = report.manifest_path.expect("manifest path");
    assert!(manifest_path.exists());
    let text = std::fs::read_to_string(&manifest_path).unwrap();
    assert!(text.contains("src/hello.txt"));
    assert!(text.contains("sha256"));
}

#[test]
fn detect_by_magic_over_extension() {
    let tmp = TempDir::new().unwrap();
    let sources = make_tree(tmp.path());
    let zip = tmp.path().join("actually-zip.7z");
    create_zip(&sources, &zip);
    assert_eq!(detect_format(&zip), ArchiveFormat::Zip);
    let info = list_archive(&zip, None).unwrap();
    assert_eq!(info.format, ArchiveFormat::Zip);
}

// Keep Seek imports used on all platforms.
#[allow(dead_code)]
fn _seek_marker(f: &mut std::fs::File) {
    let _ = f.seek(SeekFrom::Start(0));
    let _ = f.read(&mut []);
}

// ---------------------------------------------------------------------------
// Additional coverage
// ---------------------------------------------------------------------------

#[test]
fn sevenz_solid_selection_extract() {
    // Build a SOLID 7z (all files in one folder) directly with sevenz-rust,
    // then extract only the last entry: skipped solid data must be drained
    // or the last entry decodes wrong.
    let tmp = TempDir::new().unwrap();
    let out = tmp.path().join("solid.7z");
    {
        let mut writer = sevenz_rust::SevenZWriter::create(&out).unwrap();
        let contents: Vec<(&str, Vec<u8>)> = vec![
            ("one.txt", vec![b'1'; 5000]),
            ("two.txt", vec![b'2'; 5000]),
            ("three.txt", vec![b'3'; 5000]),
        ];
        let entries: Vec<sevenz_rust::SevenZArchiveEntry> = contents
            .iter()
            .map(|(name, data)| {
                let mut e = sevenz_rust::SevenZArchiveEntry::new();
                e.name = name.to_string();
                e.has_stream = true;
                e.size = data.len() as u64;
                e
            })
            .collect();
        let readers: Vec<std::io::Cursor<Vec<u8>>> =
            contents.iter().map(|(_, d)| std::io::Cursor::new(d.clone())).collect();
        let seq = sevenz_rust::SeqReader::new(readers.into_iter().map(sevenz_rust::SourceReader::new).collect());
        writer.push_archive_entries(entries, seq).unwrap();
        writer.finish().unwrap();
    }
    let dest = tmp.path().join("out");
    let mut o = extract_opts(&dest);
    o.selection = Some(vec!["three.txt".to_string()]);
    let mut p = noop_progress();
    let mut c = noop_conflict();
    let rep = extract(&out, &o, &mut p, &mut c).unwrap();
    assert_eq!(rep.files_extracted, 1, "report: {rep:?}");
    assert_eq!(read(&dest.join("three.txt")), vec![b'3'; 5000]);
    assert!(!dest.join("one.txt").exists());

    // read_entry_bytes on the last solid entry too.
    let bytes = read_entry_bytes(&out, "three.txt", None, u64::MAX).unwrap();
    assert_eq!(bytes, vec![b'3'; 5000]);
}

fn build_rar4_fixture(files: &[(&str, &[u8])]) -> Vec<u8> {
    // Minimal RAR 4.x archive with stored (method 0x30) files, built by
    // hand because no RAR writer exists in Rust/Python and RAR creation
    // is proprietary. Header CRC = low 16 bits of CRC32 over the header
    // bytes starting at HEAD_TYPE.
    fn header_crc(bytes: &[u8]) -> u16 {
        let mut h = crc32fast::Hasher::new();
        h.update(bytes);
        (h.finalize() & 0xFFFF) as u16
    }
    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(b"Rar!\x1a\x07\x00");
    // MAIN_HEAD: type 0x73, flags 0, size 13, reserved 6 bytes.
    let mut main = vec![0x73u8];
    main.extend_from_slice(&0u16.to_le_bytes());
    main.extend_from_slice(&13u16.to_le_bytes());
    main.extend_from_slice(&[0u8; 6]);
    out.extend_from_slice(&header_crc(&main).to_le_bytes());
    out.extend_from_slice(&main);
    for (name, data) in files {
        let name_bytes = name.as_bytes();
        let head_size = 32 + name_bytes.len() as u16;
        let mut head = vec![0x74u8];
        head.extend_from_slice(&0x8000u16.to_le_bytes()); // ADD_SIZE present
        head.extend_from_slice(&head_size.to_le_bytes());
        head.extend_from_slice(&(data.len() as u32).to_le_bytes()); // PACK_SIZE
        head.extend_from_slice(&(data.len() as u32).to_le_bytes()); // UNP_SIZE
        head.push(2); // HOST_OS = Unix
        let mut h = crc32fast::Hasher::new();
        h.update(data);
        head.extend_from_slice(&h.finalize().to_le_bytes()); // FILE_CRC
        head.extend_from_slice(&0x5C21_0000u32.to_le_bytes()); // FTIME (DOS)
        head.push(20); // UNP_VER 2.0
        head.push(0x30); // METHOD = store
        head.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        head.extend_from_slice(&0u32.to_le_bytes()); // ATTR
        head.extend_from_slice(name_bytes);
        out.extend_from_slice(&header_crc(&head).to_le_bytes());
        out.extend_from_slice(&head);
        out.extend_from_slice(data);
    }
    // ENDARC_HEAD: type 0x7B, flags 0, size 7.
    let mut end = vec![0x7Bu8];
    end.extend_from_slice(&0u16.to_le_bytes());
    end.extend_from_slice(&7u16.to_le_bytes());
    out.extend_from_slice(&header_crc(&end).to_le_bytes());
    out.extend_from_slice(&end);
    out
}

#[test]
fn rar4_handbuilt_fixture_extract() {
    let tmp = TempDir::new().unwrap();
    let rar = tmp.path().join("fixture.rar");
    let bytes = build_rar4_fixture(&[
        ("hello.txt", b"rar hello"),
        ("dir/data.bin", &[9u8; 300]),
    ]);
    std::fs::write(&rar, &bytes).unwrap();
    assert_eq!(detect_format(&rar), ArchiveFormat::Rar);

    let info = list_archive(&rar, None).unwrap();
    assert_eq!(info.entries.len(), 2, "entries: {:?}", info.entries);
    assert_eq!(info.entries[0].path, "hello.txt");
    assert_eq!(info.entries[0].size, 9);

    let dest = tmp.path().join("out");
    let mut p = noop_progress();
    let mut c = noop_conflict();
    let rep = extract(&rar, &extract_opts(&dest), &mut p, &mut c).unwrap();
    assert_eq!(rep.files_extracted, 2, "report: {rep:?}");
    assert_eq!(read(&dest.join("hello.txt")), b"rar hello");
    assert_eq!(read(&dest.join("dir/data.bin")), vec![9u8; 300]);
    assert!(test_archive(&rar, None).unwrap().ok);
    let entry = read_entry_bytes(&rar, "hello.txt", None, u64::MAX).unwrap();
    assert_eq!(entry, b"rar hello");
}

#[test]
fn pause_and_resume_extraction() {
    let tmp = TempDir::new().unwrap();
    let zip = make_zip_of_files(tmp.path(), &[("a.txt", &vec![b'x'; 50_000])]);
    let dest = tmp.path().join("out");
    let mut o = extract_opts(&dest);
    o.paused.store(true, std::sync::atomic::Ordering::SeqCst);
    let paused = o.paused.clone();
    let handle = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        paused.store(false, std::sync::atomic::Ordering::SeqCst);
    });
    let started = std::time::Instant::now();
    let mut p = noop_progress();
    let mut c = noop_conflict();
    let rep = extract(&zip, &o, &mut p, &mut c).unwrap();
    handle.join().unwrap();
    assert_eq!(rep.files_extracted, 1);
    assert!(started.elapsed() >= std::time::Duration::from_millis(250), "pause should delay extraction");
}

#[test]
fn delete_source_after_extract() {
    let tmp = TempDir::new().unwrap();
    let zip = make_zip_of_files(tmp.path(), &[("a.txt", b"data")]);
    let dest = tmp.path().join("out");
    let mut o = extract_opts(&dest);
    o.delete_source_after = true;
    let mut p = noop_progress();
    let mut c = noop_conflict();
    let rep = extract(&zip, &o, &mut p, &mut c).unwrap();
    assert!(rep.source_deleted);
    assert!(!zip.exists());
    assert_eq!(read(&dest.join("a.txt")), b"data");
}

#[test]
fn sevenz_split_volumes() {
    let tmp = TempDir::new().unwrap();
    let src = tmp.path().join("big.bin");
    let mut data = Vec::new();
    let mut state: u64 = 0xABCDEF;
    for _ in 0..80_000 {
        state ^= state << 13;
        state ^= state >> 7;
        data.push((state % 251) as u8);
    }
    std::fs::write(&src, &data).unwrap();
    let out = tmp.path().join("split.7z");
    let mut p = noop_progress();
    let opts = CreateOptions {
        format: CreateFormat::SevenZ,
        split_size: Some(20_000),
        ..Default::default()
    };
    let report = create_archive(&[src], &out, &opts, &mut p).unwrap();
    assert!(report.volumes.len() >= 2);
    let dest = tmp.path().join("out");
    let mut c = noop_conflict();
    let rep = extract(&report.volumes[0], &extract_opts(&dest), &mut p, &mut c).unwrap();
    assert_eq!(rep.files_extracted, 1);
    assert_eq!(read(&dest.join("big.bin")), data);
}

#[test]
fn low_space_with_selection_preserves_unselected() {
    let tmp = TempDir::new().unwrap();
    let zip = make_zip_of_files(
        tmp.path(),
        &[
            ("keep1.txt", &vec![b'1'; 3000]),
            ("skipme.txt", &vec![b'2'; 3000]),
            ("keep2.txt", &vec![b'3'; 3000]),
        ],
    );
    let dest = tmp.path().join("out");
    let mut o = extract_opts(&dest);
    o.low_space = true;
    o.keep_zip = false;
    o.selection = Some(vec!["keep1.txt".to_string(), "keep2.txt".to_string()]);
    let mut p = noop_progress();
    let mut c = noop_conflict();
    let rep = extract(&zip, &o, &mut p, &mut c).unwrap();
    assert_eq!(rep.files_extracted, 2, "report: {rep:?}");
    // Archive still exists (not fully consumed) and the unselected entry
    // is still rescue-readable from the remaining prefix.
    assert!(zip.exists());
    let dest2 = tmp.path().join("out2");
    let mut o2 = extract_opts(&dest2);
    o2.rescue = true;
    let rep2 = extract(&zip, &o2, &mut p, &mut c).unwrap();
    assert_eq!(read(&dest2.join("skipme.txt")), vec![b'2'; 3000], "rep2: {rep2:?}");
}

#[test]
fn low_space_aes_zip() {
    let tmp = TempDir::new().unwrap();
    let src = tmp.path().join("files");
    std::fs::create_dir_all(&src).unwrap();
    let mut sources = Vec::new();
    for i in 0..3 {
        let p = src.join(format!("s{i}.txt"));
        std::fs::write(&p, vec![b'a' + i as u8; 4000]).unwrap();
        sources.push(p);
    }
    let zip = tmp.path().join("secret.zip");
    let mut p = noop_progress();
    let opts = CreateOptions { password: Some("pw123".to_string()), ..Default::default() };
    create_archive(&sources, &zip, &opts, &mut p).unwrap();

    // Wrong password: fails before any truncation.
    let before = read(&zip);
    let dest = tmp.path().join("out");
    let mut o = extract_opts(&dest);
    o.low_space = true;
    o.keep_zip = false;
    o.password = Some("wrong".to_string());
    let mut c = noop_conflict();
    let err = extract(&zip, &o, &mut p, &mut c).unwrap_err();
    assert!(matches!(err, EngineError::WrongPassword), "got {err:?}");
    assert_eq!(read(&zip), before, "wrong password must not truncate anything");

    // Correct password: extracts and consumes.
    o.password = Some("pw123".to_string());
    let rep = extract(&zip, &o, &mut p, &mut c).unwrap();
    assert_eq!(rep.files_extracted, 3);
    assert!(!zip.exists());
    assert_eq!(read(&dest.join("s1.txt")), vec![b'b'; 4000]);
}

#[test]
fn auto_rescue_without_flag() {
    let tmp = TempDir::new().unwrap();
    let zip = make_zip_of_files(
        tmp.path(),
        &[("a.txt", b"aaaaaaaaaaaaaaaa"), ("b.txt", b"bbbbbbbbbbbbbbbb")],
    );
    let mut data = read(&zip);
    let cd = find_subslice(&data, b"PK\x01\x02").unwrap();
    data.truncate(cd);
    std::fs::write(&zip, &data).unwrap();
    // Normal list fails (no CD)...
    assert!(list_archive(&zip, None).is_err());
    // ...but extract auto-falls-back to rescue.
    let dest = tmp.path().join("out");
    let mut p = noop_progress();
    let mut c = noop_conflict();
    let rep = extract(&zip, &extract_opts(&dest), &mut p, &mut c).unwrap();
    assert!(rep.rescue_used);
    assert_eq!(rep.files_extracted, 2);
}

#[test]
fn convert_zip_to_zip_preserves_comment() {
    let tmp = TempDir::new().unwrap();
    let sources = make_tree(tmp.path());
    let zip = tmp.path().join("a.zip");
    create_zip(&sources, &zip);
    set_comment(&zip, "preserved comment").unwrap();
    let zip2 = tmp.path().join("b.zip");
    let mut p = noop_progress();
    convert_archive(&zip, CreateFormat::Zip, &zip2, None, None, &mut p).unwrap();
    assert_eq!(get_comment(&zip2).unwrap().as_deref(), Some("preserved comment"));
}

#[test]
fn error_variants_and_unsupported_ops() {
    let tmp = TempDir::new().unwrap();
    let sources = make_tree(tmp.path());
    let seven = tmp.path().join("a.7z");
    let mut p = noop_progress();
    let opts = CreateOptions { format: CreateFormat::SevenZ, ..Default::default() };
    create_archive(&sources, &seven, &opts, &mut p).unwrap();
    // 7z comment: get -> None, set -> Unsupported.
    assert_eq!(get_comment(&seven).unwrap(), None);
    assert!(matches!(set_comment(&seven, "x").unwrap_err(), EngineError::Unsupported(_)));
    // Entry not found.
    let err = read_entry_bytes(&seven, "nope.txt", None, 10).unwrap_err();
    assert!(matches!(err, EngineError::EntryNotFound(_)), "got {err:?}");
    // TAR delete -> Unsupported.
    let tar_path = build_tar(tmp.path(), "x.tar", "none");
    let err = delete_entries(&tar_path, &["inner/hello.txt".to_string()], None).unwrap_err();
    assert!(matches!(err, EngineError::Unsupported(_)), "got {err:?}");
    // Unknown format.
    let mystery = tmp.path().join("mystery.bin");
    std::fs::write(&mystery, b"????????").unwrap();
    assert!(matches!(
        list_archive(&mystery, None).unwrap_err(),
        EngineError::Unsupported(_)
    ));
}

#[test]
fn normal_extract_crc_failure_continues() {
    let tmp = TempDir::new().unwrap();
    let src = tmp.path().join("files");
    std::fs::create_dir_all(&src).unwrap();
    let mut sources = Vec::new();
    for name in ["g1.txt", "bad.txt", "g2.txt"] {
        let p = src.join(name);
        std::fs::write(&p, vec![b'z'; 1500]).unwrap();
        sources.push(p);
    }
    let zip = tmp.path().join("a.zip");
    let mut p = noop_progress();
    let opts = CreateOptions { level: 0, ..Default::default() };
    create_archive(&sources, &zip, &opts, &mut p).unwrap();
    // Flip a byte in bad.txt stored data (CD intact -> normal mode CRC fail).
    let mut data = read(&zip);
    let name_pos = find_subslice(&data, b"bad.txt").unwrap();
    let header_start = name_pos - 30;
    let extra_len = u16::from_le_bytes([data[header_start + 28], data[header_start + 29]]) as usize;
    data[name_pos + 7 + extra_len + 10] ^= 0xFF;
    std::fs::write(&zip, &data).unwrap();

    let test = test_archive(&zip, None).unwrap();
    assert!(!test.ok);
    assert_eq!(test.failures.len(), 1);
    assert_eq!(test.failures[0].0, "bad.txt");

    let dest = tmp.path().join("out");
    let mut c = noop_conflict();
    let rep = extract(&zip, &extract_opts(&dest), &mut p, &mut c).unwrap();
    assert_eq!(rep.files_extracted, 2, "report: {rep:?}");
    assert_eq!(rep.failed.len(), 1);
    assert!(!dest.join("bad.txt").exists());
}

#[test]
fn sfx_zip_with_junk_prefix() {
    let tmp = TempDir::new().unwrap();
    let zip = make_zip_of_files(tmp.path(), &[("a.txt", b"sfx content")]);
    let zip_bytes = read(&zip);
    let sfx = tmp.path().join("setup.exe");
    let mut sfx_bytes = b"MZ fake executable stub bytes....".to_vec();
    sfx_bytes.extend_from_slice(&zip_bytes);
    std::fs::write(&sfx, &sfx_bytes).unwrap();

    assert_eq!(detect_format(&sfx), ArchiveFormat::Zip);
    let info = list_archive(&sfx, None).unwrap();
    assert_eq!(info.entries.len(), 1);
    let dest = tmp.path().join("out");
    let mut p = noop_progress();
    let mut c = noop_conflict();
    let rep = extract(&sfx, &extract_opts(&dest), &mut p, &mut c).unwrap();
    assert_eq!(rep.files_extracted, 1);
    assert_eq!(read(&dest.join("a.txt")), b"sfx content");
}

#[test]
fn empty_directory_source() {
    let tmp = TempDir::new().unwrap();
    let empty = tmp.path().join("emptydir");
    std::fs::create_dir_all(&empty).unwrap();
    let zip = tmp.path().join("e.zip");
    create_zip(&[empty], &zip);
    let info = list_archive(&zip, None).unwrap();
    assert!(info.entries.iter().any(|e| e.path == "emptydir" && e.is_dir), "entries: {:?}", info.entries);
    let dest = tmp.path().join("out");
    let mut p = noop_progress();
    let mut c = noop_conflict();
    extract(&zip, &extract_opts(&dest), &mut p, &mut c).unwrap();
    assert!(dest.join("emptydir").is_dir());
}

#[cfg(unix)]
fn fake_rar_tool(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let script = dir.join("rar");
    let body = r#"#!/bin/sh
archive=""
for a in "$@"; do
  case "$a" in
    @*) ;;
    -*) ;;
    a) ;;
    *) archive="$a" ;;
  esac
done
echo "Creating archive $archive"
echo "Adding file   100%"
printf 'Rar!fake' > "$archive"
exit 0
"#;
    std::fs::write(&script, body).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

#[cfg(unix)]
#[test]
fn rar_create_via_user_tool() {
    let tmp = TempDir::new().unwrap();
    let tool = fake_rar_tool(tmp.path());
    let sources = make_tree(tmp.path());
    let out = tmp.path().join("made.rar");
    let opts = CreateOptions {
        format: CreateFormat::Rar,
        rar_tool: Some(tool),
        solid: true,
        recovery_record: true,
        ..Default::default()
    };
    let mut p = noop_progress();
    let report = create_archive(&sources, &out, &opts, &mut p).unwrap();
    assert!(report.files_added > 0);
    assert!(report.bytes_out > 0);
    assert!(out.exists());
}

#[test]
fn rar_create_without_tool_errors() {
    let tmp = TempDir::new().unwrap();
    let sources = make_tree(tmp.path());
    let out = tmp.path().join("nope.rar");
    let opts = CreateOptions {
        format: CreateFormat::Rar,
        rar_tool: Some(tmp.path().join("missing-rar.exe")),
        ..Default::default()
    };
    let mut p = noop_progress();
    let res = create_archive(&sources, &out, &opts, &mut p);
    assert!(
        matches!(res, Err(EngineError::RarToolNotFound(_))),
        "{res:?}"
    );
    assert!(!out.exists());
}

// ---------------------------------------------------------------------------
// Large-archive performance (v0.2.2 smoothness work)
// ---------------------------------------------------------------------------

#[test]
fn large_archive_listing_and_extract() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("big");
    // 200 folders x 25 files = 5,000 entries, plus one 32 MiB file.
    for f in 0..200 {
        let dir = root.join(format!("folder{f:03}/sub"));
        std::fs::create_dir_all(&dir).unwrap();
        for i in 0..25 {
            std::fs::write(dir.join(format!("file{i:02}.dat")), vec![7u8; 2048]).unwrap();
        }
    }
    std::fs::write(root.join("large.bin"), vec![3u8; 32 * 1024 * 1024]).unwrap();

    let out = tmp.path().join("big.zip");
    let mut p = noop_progress();
    let report = create_archive(&[root], &out, &CreateOptions::default(), &mut p).unwrap();
    assert_eq!(report.files_added, 5001);

    let t0 = std::time::Instant::now();
    let info = list_archive(&out, None).unwrap();
    let list_ms = t0.elapsed().as_millis();
    assert!(info.entries.len() >= 5001, "entries: {}", info.entries.len());
    // Listing reads the central directory only; even a slow CI box
    // must stay far below a second for 5k entries.
    assert!(list_ms < 1000, "listing took {list_ms} ms");

    let dest = tmp.path().join("out");
    let mut p = noop_progress();
    let mut c = noop_conflict();
    let t0 = std::time::Instant::now();
    let report = extract(&out, &extract_opts(&dest), &mut p, &mut c).unwrap();
    let extract_ms = t0.elapsed().as_millis();
    assert_eq!(report.files_extracted, 5001);
    assert!(report.failed.is_empty(), "failures: {:?}", report.failed);
    assert_eq!(read(&dest.join("big/large.bin")).len(), 32 * 1024 * 1024);
    eprintln!("large archive: list {list_ms} ms, extract {extract_ms} ms (5001 files, 32 MiB largest)");
}
