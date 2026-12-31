//! Integration tests for read-only ISO 9660/Joliet support.
//!
//! Fixtures are synthetic ISO images built sector by sector in this
//! file (no binary blobs, no external ISO authoring tool needed):
//! volume descriptors at sector 16+, directory records packed into
//! 2048-byte logical blocks, file data in allocated extents.

use std::path::{Path, PathBuf};

use archiver_engine::*;
use tempfile::TempDir;

const SECTOR: usize = 2048;
const FLAG_DIR: u8 = 0x02;
const FLAG_MULTI: u8 = 0x80;

fn noop_progress() -> impl FnMut(Progress) -> Control {
    |_p| Control::Continue
}
fn noop_conflict() -> impl FnMut(&Path) -> ConflictDecision {
    |_p| ConflictDecision::Replace
}
fn extract_opts(dest: &Path) -> ExtractOptions {
    ExtractOptions {
        dest: dest.to_path_buf(),
        conflict: ConflictPolicy::Replace,
        ..Default::default()
    }
}

// ---------------------------------------------------------------------------
// Synthetic ISO builder
// ---------------------------------------------------------------------------

struct Img {
    data: Vec<u8>,
    next_sector: u32,
}

impl Img {
    fn new() -> Self {
        // Sectors 0-15 system area, 16-19 reserved for descriptors.
        Img {
            data: vec![0u8; 20 * SECTOR],
            next_sector: 20,
        }
    }
    fn ensure_sectors(&mut self, sectors: u32) {
        let need = sectors as usize * SECTOR;
        if self.data.len() < need {
            self.data.resize(need, 0);
        }
    }
    /// Allocate `bytes` in fresh sectors; returns (extent location,
    /// data length) for a directory record.
    fn alloc(&mut self, bytes: &[u8]) -> (u32, u32) {
        let loc = self.next_sector;
        let sectors = ((bytes.len() + SECTOR - 1) / SECTOR).max(1) as u32;
        self.ensure_sectors(loc + sectors);
        let start = loc as usize * SECTOR;
        self.data[start..start + bytes.len()].copy_from_slice(bytes);
        self.next_sector += sectors;
        (loc, bytes.len() as u32)
    }
    fn write_sector(&mut self, sector: u32, bytes: &[u8]) {
        self.ensure_sectors(sector + 1);
        let start = sector as usize * SECTOR;
        self.data[start..start + bytes.len()].copy_from_slice(bytes);
    }
    fn finish(mut self, primary_root: (u32, u32), joliet_root: Option<(u32, u32)>) -> Vec<u8> {
        self.write_sector(16, &volume_descriptor(1, primary_root, false));
        let mut term_sector = 17;
        if let Some(root) = joliet_root {
            self.write_sector(17, &volume_descriptor(2, root, true));
            term_sector = 18;
        }
        let mut term = vec![0u8; SECTOR];
        term[0] = 255;
        term[1..6].copy_from_slice(b"CD001");
        term[6] = 1;
        self.write_sector(term_sector, &term);
        self.data
    }
}

fn both_u32(buf: &mut [u8], offset: usize, value: u32) {
    buf[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    buf[offset + 4..offset + 8].copy_from_slice(&value.to_be_bytes());
}
fn both_u16(buf: &mut [u8], offset: usize, value: u16) {
    buf[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    buf[offset + 2..offset + 4].copy_from_slice(&value.to_be_bytes());
}

fn volume_descriptor(kind: u8, root: (u32, u32), joliet: bool) -> Vec<u8> {
    let mut vd = vec![0u8; SECTOR];
    vd[0] = kind;
    vd[1..6].copy_from_slice(b"CD001");
    vd[6] = 1;
    for b in &mut vd[8..72] {
        *b = b' ';
    }
    vd[8..13].copy_from_slice(b"LINUX");
    vd[40..48].copy_from_slice(b"ZIPRAR_ISO_TEST"[..8].as_ref());
    both_u32(&mut vd, 80, 4096); // volume space size
    if joliet {
        vd[88..91].copy_from_slice(&[0x25, 0x2F, 0x45]); // %/E UCS-2 level 3
    }
    both_u16(&mut vd, 120, 1); // volume set size
    both_u16(&mut vd, 124, 1); // volume sequence number
    both_u16(&mut vd, 128, SECTOR as u16); // logical block size
    both_u32(&mut vd, 132, 10); // path table size
    vd[140..144].copy_from_slice(&19u32.to_le_bytes()); // type L path table
    let root_rec = rec(&[0], root.0, root.1, FLAG_DIR);
    vd[156..156 + root_rec.len()].copy_from_slice(&root_rec);
    vd
}

/// One directory record. Recording date is 2024-05-06 07:08:09 GMT+8.
fn rec(name: &[u8], extent: u32, size: u32, flags: u8) -> Vec<u8> {
    rec_full(name, extent, size, flags, &[], 0, 0)
}
fn rec_su(name: &[u8], extent: u32, size: u32, flags: u8, system_use: &[u8]) -> Vec<u8> {
    rec_full(name, extent, size, flags, system_use, 0, 0)
}
fn rec_full(
    name: &[u8],
    extent: u32,
    size: u32,
    flags: u8,
    system_use: &[u8],
    unit_size: u8,
    gap_size: u8,
) -> Vec<u8> {
    let pad = if name.len() % 2 == 0 { 1 } else { 0 };
    let mut len = 33 + name.len() + pad + system_use.len();
    if len % 2 == 1 {
        len += 1;
    }
    let mut r = vec![0u8; len];
    r[0] = len as u8;
    both_u32(&mut r, 2, extent);
    both_u32(&mut r, 10, size);
    r[18..25].copy_from_slice(&[124, 5, 6, 7, 8, 9, 32]);
    r[25] = flags;
    r[26] = unit_size;
    r[27] = gap_size;
    both_u16(&mut r, 28, 1);
    r[32] = name.len() as u8;
    r[33..33 + name.len()].copy_from_slice(name);
    let su = 33 + name.len() + pad;
    r[su..su + system_use.len()].copy_from_slice(system_use);
    r
}

/// Pack records into directory extent bytes: records never cross a
/// 2048-byte block boundary, zero padding fills the rest of a block.
fn dir_bytes(records: Vec<Vec<u8>>) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    for record in records {
        let pos_in_block = out.len() % SECTOR;
        if pos_in_block + record.len() > SECTOR {
            out.resize(out.len() + (SECTOR - pos_in_block), 0);
        }
        out.extend_from_slice(&record);
    }
    let rem = out.len() % SECTOR;
    if rem != 0 {
        out.resize(out.len() + (SECTOR - rem), 0);
    }
    if out.is_empty() {
        out.resize(SECTOR, 0);
    }
    out
}

fn dot_records(self_extent: (u32, u32)) -> Vec<Vec<u8>> {
    vec![
        rec(&[0], self_extent.0, self_extent.1, FLAG_DIR),
        rec(&[1], self_extent.0, self_extent.1, FLAG_DIR),
    ]
}

fn joliet(name: &str) -> Vec<u8> {
    name.encode_utf16()
        .flat_map(|u| u.to_be_bytes())
        .collect()
}

/// Rock Ridge NM system-use entry; `flags` bit 0 = name continues.
fn nm(name: &[u8], flags: u8) -> Vec<u8> {
    let mut e = vec![b'N', b'M', (5 + name.len()) as u8, 1, flags];
    e.extend_from_slice(name);
    e
}
/// SUSP CE continuation entry (both-endian fields).
fn ce(block: u32, offset: u32, length: u32) -> Vec<u8> {
    let mut e = vec![0u8; 28];
    e[0] = b'C';
    e[1] = b'E';
    e[2] = 28;
    e[3] = 1;
    both_u32(&mut e, 4, block);
    both_u32(&mut e, 12, offset);
    both_u32(&mut e, 20, length);
    e
}

fn write_img(tmp: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = tmp.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

/// PVD + Joliet image: "Hello World.txt", "My Docs/Read Me First.txt",
/// "empty file.txt" in the Joliet tree; 8.3 names in the primary tree.
fn build_joliet_iso() -> Vec<u8> {
    let mut img = Img::new();
    let hello = img.alloc(b"Hello from ISO!");
    let readme = img.alloc(b"Read me first, please.");
    // Primary tree.
    let pvd_docs_placeholder = (0u32, SECTOR as u32);
    let pvd_docs = {
        let mut recs = dot_records(pvd_docs_placeholder);
        recs.push(rec(b"README.TXT;1", readme.0, readme.1, 0));
        img.alloc(&dir_bytes(recs))
    };
    let pvd_root = {
        let mut recs = dot_records((0, SECTOR as u32));
        recs.push(rec(b"HELLO.TXT;1", hello.0, hello.1, 0));
        recs.push(rec(b"DOCS", pvd_docs.0, pvd_docs.1, FLAG_DIR));
        recs.push(rec(b"EMPTY.TXT;1", 0, 0, 0));
        img.alloc(&dir_bytes(recs))
    };
    // Joliet tree over the same file extents.
    let joliet_docs = {
        let mut recs = dot_records((0, SECTOR as u32));
        recs.push(rec(&joliet("Read Me First.txt;1"), readme.0, readme.1, 0));
        img.alloc(&dir_bytes(recs))
    };
    let joliet_root = {
        let mut recs = dot_records((0, SECTOR as u32));
        recs.push(rec(&joliet("Hello World.txt;1"), hello.0, hello.1, 0));
        recs.push(rec(&joliet("My Docs"), joliet_docs.0, joliet_docs.1, FLAG_DIR));
        recs.push(rec(&joliet("empty file.txt;1"), 0, 0, 0));
        img.alloc(&dir_bytes(recs))
    };
    img.finish(pvd_root, Some(joliet_root))
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn iso_joliet_list_extract_test() {
    let tmp = TempDir::new().unwrap();
    let path = write_img(tmp.path(), "test.iso", &build_joliet_iso());
    assert_eq!(detect_format(&path), ArchiveFormat::Iso);

    let info = list_archive(&path, None).unwrap();
    assert_eq!(info.format, ArchiveFormat::Iso);
    let paths: Vec<&str> = info.entries.iter().map(|e| e.path.as_str()).collect();
    assert_eq!(
        paths,
        vec![
            "Hello World.txt",
            "My Docs",
            "My Docs/Read Me First.txt",
            "empty file.txt"
        ],
        "Joliet names must win over 8.3 primary names"
    );
    assert!(info.entries.iter().all(|e| e.method == "Joliet"));
    assert_eq!(info.entries[0].size, 15);
    assert_eq!(info.entries[0].packed_size, 15);
    assert!(info.entries[1].is_dir);
    assert!(info.entries[0].modified.is_some());
    assert_eq!(info.total_size, 15 + 22);

    let dest = tmp.path().join("out");
    let mut p = noop_progress();
    let mut c = noop_conflict();
    let rep = extract(&path, &extract_opts(&dest), &mut p, &mut c).unwrap();
    assert_eq!(rep.files_extracted, 3, "report: {rep:?}");
    assert!(rep.failed.is_empty());
    assert_eq!(std::fs::read(dest.join("Hello World.txt")).unwrap(), b"Hello from ISO!");
    assert_eq!(
        std::fs::read(dest.join("My Docs/Read Me First.txt")).unwrap(),
        b"Read me first, please."
    );
    assert_eq!(std::fs::read(dest.join("empty file.txt")).unwrap(), b"");

    let test = test_archive(&path, None).unwrap();
    assert!(test.ok, "failures: {:?}", test.failures);
    assert_eq!(test.entries_tested, 4);

    // Preview read with cap, drag-out temp extraction, search.
    assert_eq!(read_entry_bytes(&path, "Hello World.txt", None, 5).unwrap(), b"Hello");
    let temp = extract_entry_to_temp(&path, "My Docs/Read Me First.txt", None).unwrap();
    assert_eq!(std::fs::read(&temp).unwrap(), b"Read me first, please.");
    let hits = search_in_archives(&[path.clone()], "hello");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].entry, "Hello World.txt");

    // Convert ISO -> ZIP through the generic path.
    let zip = tmp.path().join("converted.zip");
    convert_archive(&path, CreateFormat::Zip, &zip, None, None, &mut p).unwrap();
    let zinfo = list_archive(&zip, None).unwrap();
    assert!(zinfo.entries.iter().any(|e| e.path == "Hello World.txt"));

    // Read-only guarantees.
    let err = delete_entries(&path, &["Hello World.txt".to_string()], None).unwrap_err();
    assert!(matches!(err, EngineError::Unsupported(_)), "got {err:?}");
    assert!(set_comment(&path, "nope").is_err());
    assert_eq!(get_comment(&path).unwrap(), None);

    // Low-space is ZIP-only: ISO falls back and leaves the source alone.
    let dest2 = tmp.path().join("out2");
    let mut o = extract_opts(&dest2);
    o.low_space = true;
    o.keep_zip = false;
    let rep = extract(&path, &o, &mut p, &mut c).unwrap();
    assert!(rep.low_space_fallback);
    assert_eq!(rep.files_extracted, 3);
    assert!(path.exists());
}

#[test]
fn iso_plain_primary_names() {
    let tmp = TempDir::new().unwrap();
    let mut img = Img::new();
    let a = img.alloc(b"alpha");
    let b = img.alloc(b"beta");
    let c = img.alloc(b"gamma");
    let root = {
        let mut recs = dot_records((0, SECTOR as u32));
        recs.push(rec(b"HELLO.TXT;1", a.0, a.1, 0));
        recs.push(rec(b"FILE.;1", b.0, b.1, 0));
        recs.push(rec(b"NOEXT;1", c.0, c.1, 0));
        img.alloc(&dir_bytes(recs))
    };
    let path = write_img(tmp.path(), "plain.iso", &img.finish(root, None));
    let info = list_archive(&path, None).unwrap();
    let paths: Vec<&str> = info.entries.iter().map(|e| e.path.as_str()).collect();
    assert_eq!(paths, vec!["HELLO.TXT", "FILE", "NOEXT"]);
    assert!(info.entries.iter().all(|e| e.method == "ISO9660"));
    let dest = tmp.path().join("out");
    let mut p = noop_progress();
    let mut cf = noop_conflict();
    extract(&path, &extract_opts(&dest), &mut p, &mut cf).unwrap();
    assert_eq!(std::fs::read(dest.join("HELLO.TXT")).unwrap(), b"alpha");
}

#[test]
fn iso_rock_ridge_names_ce_symlink_and_traversal() {
    let tmp = TempDir::new().unwrap();
    let mut img = Img::new();
    let long = img.alloc(b"long name content");
    let split = img.alloc(b"split content");
    let evil = img.alloc(b"evil content");
    let inner = img.alloc(b"inner content");
    // CE continuation area holding the second half of a split NM name.
    let ce_area = nm(b"part-two.txt", 0);
    let ce_loc = img.alloc(&ce_area);
    // Subdirectory with Rock Ridge names.
    let sub = {
        let mut recs = dot_records((0, SECTOR as u32));
        recs.push(rec_su(b"INNER.TXT;1", inner.0, inner.1, 0, &nm(b"a/b.txt", 0)));
        img.alloc(&dir_bytes(recs))
    };
    let root = {
        let mut recs = dot_records((0, SECTOR as u32));
        recs.push(rec_su(
            b"LONGFI_1.TXT;1",
            long.0,
            long.1,
            0,
            &nm(b"a very long lowercase name.txt", 0),
        ));
        let mut split_su = nm(b"split-name-part-one-", 1);
        split_su.extend_from_slice(&ce(ce_loc.0, 0, ce_area.len() as u32));
        recs.push(rec_su(b"SPLIT.TXT;1", split.0, split.1, 0, &split_su));
        // Symlink: NM name + SL entry, zero-size extent.
        let mut link_su = nm(b"my-link", 0);
        link_su.extend_from_slice(&[b'S', b'L', 5, 1, 0]);
        recs.push(rec_su(b"LINK;1", 0, 0, 0, &link_su));
        recs.push(rec_su(b"EVIL.TXT;1", evil.0, evil.1, 0, &nm(b"../../evil.txt", 0)));
        recs.push(rec_su(b"SUBDIR", sub.0, sub.1, FLAG_DIR, &nm(b"sub dir", 0)));
        img.alloc(&dir_bytes(recs))
    };
    // A Joliet tree exists too; Rock Ridge names must win.
    let joliet_root = {
        let mut recs = dot_records((0, SECTOR as u32));
        recs.push(rec(&joliet("Joliet Name.txt;1"), long.0, long.1, 0));
        img.alloc(&dir_bytes(recs))
    };
    let path = write_img(tmp.path(), "rr.iso", &img.finish(root, Some(joliet_root)));

    let info = list_archive(&path, None).unwrap();
    let paths: Vec<&str> = info.entries.iter().map(|e| e.path.as_str()).collect();
    assert_eq!(
        paths,
        vec![
            "a very long lowercase name.txt",
            "split-name-part-one-part-two.txt",
            "my-link",
            ".._.._evil.txt",
            "sub dir",
            "sub dir/a_b.txt"
        ],
        "Rock Ridge names, CE continuation and component sanitization"
    );
    let link = info.entries.iter().find(|e| e.path == "my-link").unwrap();
    assert!(link.method.contains("symlink"), "method: {}", link.method);
    assert_eq!(link.size, 0);

    let dest = tmp.path().join("out");
    let mut p = noop_progress();
    let mut c = noop_conflict();
    let rep = extract(&path, &extract_opts(&dest), &mut p, &mut c).unwrap();
    assert!(rep.failed.is_empty(), "report: {rep:?}");
    assert_eq!(
        std::fs::read(dest.join("a very long lowercase name.txt")).unwrap(),
        b"long name content"
    );
    assert_eq!(
        std::fs::read(dest.join("split-name-part-one-part-two.txt")).unwrap(),
        b"split content"
    );
    assert_eq!(std::fs::read(dest.join(".._.._evil.txt")).unwrap(), b"evil content");
    assert!(!tmp.path().join("evil.txt").exists(), "traversal must stay in dest");
    assert_eq!(std::fs::read(dest.join("my-link")).unwrap(), b"");
    assert_eq!(std::fs::read(dest.join("sub dir/a_b.txt")).unwrap(), b"inner content");
    assert!(test_archive(&path, None).unwrap().ok);
}

#[test]
fn iso_multi_extent_large_streaming_and_cancel() {
    let tmp = TempDir::new().unwrap();
    // ~5 MiB file split over two non-contiguous extents, the shape
    // of a >4 GiB file in a real image (each extent is u32-sized).
    let pattern = |start: usize, len: usize| -> Vec<u8> {
        (0..len).map(|i| (((start + i) * 31 + 7) % 251) as u8).collect()
    };
    let part1 = pattern(0, 3 * 1024 * 1024 + 123);
    let part2 = pattern(part1.len(), 2 * 1024 * 1024 + 7);
    let mut expected = part1.clone();
    expected.extend_from_slice(&part2);

    let mut img = Img::new();
    let ext1 = img.alloc(&part1);
    let _gap = img.alloc(&vec![0xEEu8; SECTOR * 3]);
    let ext2 = img.alloc(&part2);
    let small = img.alloc(b"small");
    let root = {
        let mut recs = dot_records((0, SECTOR as u32));
        recs.push(rec(b"BIG.BIN;1", ext1.0, ext1.1, FLAG_MULTI));
        recs.push(rec(b"BIG.BIN;1", ext2.0, ext2.1, 0));
        recs.push(rec(b"SMALL.TXT;1", small.0, small.1, 0));
        img.alloc(&dir_bytes(recs))
    };
    let path = write_img(tmp.path(), "big.iso", &img.finish(root, None));

    let info = list_archive(&path, None).unwrap();
    assert_eq!(info.entries.len(), 2, "multi-extent records merge into one entry");
    assert_eq!(info.entries[0].path, "BIG.BIN");
    assert_eq!(info.entries[0].size, expected.len() as u64);

    let dest = tmp.path().join("out");
    let mut p = noop_progress();
    let mut c = noop_conflict();
    let rep = extract(&path, &extract_opts(&dest), &mut p, &mut c).unwrap();
    assert_eq!(rep.files_extracted, 2);
    assert_eq!(rep.bytes_written, expected.len() as u64 + 5);
    assert_eq!(std::fs::read(dest.join("BIG.BIN")).unwrap(), expected);
    assert!(test_archive(&path, None).unwrap().ok);
    assert_eq!(
        read_entry_bytes(&path, "BIG.BIN", None, 4).unwrap(),
        expected[..4]
    );
    let temp = extract_entry_to_temp(&path, "BIG.BIN", None).unwrap();
    assert_eq!(std::fs::read(&temp).unwrap(), expected);

    // Cancel mid-stream: partial output is removed.
    let dest2 = tmp.path().join("out2");
    let mut calls = 0usize;
    let mut cancel_cb = |_p: Progress| {
        calls += 1;
        if calls > 3 {
            Control::Cancel
        } else {
            Control::Continue
        }
    };
    let err = extract(&path, &extract_opts(&dest2), &mut cancel_cb, &mut c).unwrap_err();
    assert!(matches!(err, EngineError::Cancelled), "got {err:?}");
    assert!(!dest2.join("BIG.BIN").exists(), "partial file must be removed on cancel");
}

#[test]
fn iso_many_entries_directory_padding_and_selection() {
    let tmp = TempDir::new().unwrap();
    let mut img = Img::new();
    let data = img.alloc(b"shared");
    let root = {
        let mut recs = dot_records((0, SECTOR as u32));
        for i in 0..120 {
            recs.push(rec(format!("F{i:03}.TXT;1").as_bytes(), data.0, data.1, 0));
        }
        // Directory records span several blocks with zero padding.
        img.alloc(&dir_bytes(recs))
    };
    let path = write_img(tmp.path(), "many.iso", &img.finish(root, None));
    let info = list_archive(&path, None).unwrap();
    assert_eq!(info.entries.len(), 120);
    assert_eq!(info.entries[119].path, "F119.TXT");

    let dest = tmp.path().join("out");
    let mut o = extract_opts(&dest);
    o.selection = Some(vec!["F042.TXT".to_string()]);
    let mut p = noop_progress();
    let mut c = noop_conflict();
    let rep = extract(&path, &o, &mut p, &mut c).unwrap();
    assert_eq!(rep.files_extracted, 1);
    assert_eq!(std::fs::read(dest.join("F042.TXT")).unwrap(), b"shared");
    assert!(!dest.join("F041.TXT").exists());
}

#[test]
fn iso_truncated_file_fails_per_entry() {
    let tmp = TempDir::new().unwrap();
    let mut img = Img::new();
    let good = img.alloc(b"good data");
    let root = {
        let mut recs = dot_records((0, SECTOR as u32));
        recs.push(rec(b"GOOD.TXT;1", good.0, good.1, 0));
        // Extent far past the end of the image.
        recs.push(rec(b"GONE.BIN;1", 9999, 100_000, 0));
        img.alloc(&dir_bytes(recs))
    };
    let path = write_img(tmp.path(), "truncated.iso", &img.finish(root, None));

    // Listing still works; test and extract fail only the bad entry.
    let info = list_archive(&path, None).unwrap();
    assert_eq!(info.entries.len(), 2);
    let test = test_archive(&path, None).unwrap();
    assert!(!test.ok);
    assert_eq!(test.failures.len(), 1);
    assert_eq!(test.failures[0].0, "GONE.BIN");

    let dest = tmp.path().join("out");
    let mut p = noop_progress();
    let mut c = noop_conflict();
    let rep = extract(&path, &extract_opts(&dest), &mut p, &mut c).unwrap();
    assert_eq!(rep.files_extracted, 1, "report: {rep:?}");
    assert_eq!(rep.failed.len(), 1);
    assert_eq!(rep.failed[0].0, "GONE.BIN");
    assert_eq!(std::fs::read(dest.join("GOOD.TXT")).unwrap(), b"good data");
    assert!(!dest.join("GONE.BIN").exists(), "partial output must be removed");
}

#[test]
fn iso_interleaved_entry_fails_per_entry() {
    let tmp = TempDir::new().unwrap();
    let mut img = Img::new();
    let xa = img.alloc(&vec![1u8; SECTOR * 2]);
    let good = img.alloc(b"good");
    let root = {
        let mut recs = dot_records((0, SECTOR as u32));
        recs.push(rec_full(b"XA.DAT;1", xa.0, xa.1, 0, &[], 1, 1));
        recs.push(rec(b"GOOD.TXT;1", good.0, good.1, 0));
        img.alloc(&dir_bytes(recs))
    };
    let path = write_img(tmp.path(), "xa.iso", &img.finish(root, None));
    let info = list_archive(&path, None).unwrap();
    assert_eq!(info.entries[0].size, (SECTOR * 2) as u64);
    let test = test_archive(&path, None).unwrap();
    assert!(!test.ok);
    assert_eq!(test.failures[0].0, "XA.DAT");
    let dest = tmp.path().join("out");
    let mut p = noop_progress();
    let mut c = noop_conflict();
    let rep = extract(&path, &extract_opts(&dest), &mut p, &mut c).unwrap();
    assert_eq!(rep.files_extracted, 1);
    assert_eq!(rep.failed.len(), 1);
}

#[test]
fn iso_udf_only_is_unsupported_with_clear_error() {
    let tmp = TempDir::new().unwrap();
    let mut img = vec![0u8; 40 * SECTOR];
    img[16 * SECTOR + 1..16 * SECTOR + 6].copy_from_slice(b"NSR03");
    img[17 * SECTOR + 1..17 * SECTOR + 6].copy_from_slice(b"TEA01");
    let path = write_img(tmp.path(), "udf.iso", &img);
    assert_eq!(detect_format(&path), ArchiveFormat::Iso);
    let err = list_archive(&path, None).unwrap_err();
    assert!(matches!(err, EngineError::Unsupported(_)), "got {err:?}");
    assert!(err.to_string().contains("UDF"), "error: {err}");
    // Same image without the .iso extension still detects as a disc.
    let renamed = write_img(tmp.path(), "udf.img", &img);
    assert_eq!(detect_format(&renamed), ArchiveFormat::Iso);
}

#[test]
fn iso_detect_magic_and_fake_file() {
    let tmp = TempDir::new().unwrap();
    // ISO content under a wrong extension: magic wins.
    let renamed = write_img(tmp.path(), "disc.bin", &build_joliet_iso());
    assert_eq!(detect_format(&renamed), ArchiveFormat::Iso);
    assert_eq!(list_archive(&renamed, None).unwrap().entries.len(), 4);

    // ZIP content named .iso: magic wins the other way.
    let src = tmp.path().join("hello.txt");
    std::fs::write(&src, b"hi").unwrap();
    let zip_named_iso = tmp.path().join("actually-zip.iso");
    let mut p = noop_progress();
    create_archive(&[src], &zip_named_iso, &CreateOptions::default(), &mut p).unwrap();
    assert_eq!(detect_format(&zip_named_iso), ArchiveFormat::Zip);

    // Fake .iso: extension detection, clean error, no panic.
    let fake = write_img(tmp.path(), "fake.iso", b"this is not an iso image at all");
    assert_eq!(detect_format(&fake), ArchiveFormat::Iso);
    assert!(list_archive(&fake, None).is_err());
    let dest = tmp.path().join("out");
    let mut c = noop_conflict();
    assert!(extract(&fake, &extract_opts(&dest), &mut p, &mut c).is_err());
}

#[test]
fn iso_empty_image() {
    let tmp = TempDir::new().unwrap();
    let mut img = Img::new();
    let root = img.alloc(&dir_bytes(dot_records((0, SECTOR as u32))));
    let path = write_img(tmp.path(), "empty.iso", &img.finish(root, None));
    let info = list_archive(&path, None).unwrap();
    assert!(info.entries.is_empty());
    let dest = tmp.path().join("out");
    let mut p = noop_progress();
    let mut c = noop_conflict();
    let rep = extract(&path, &extract_opts(&dest), &mut p, &mut c).unwrap();
    assert_eq!(rep.files_extracted, 0);
    assert!(test_archive(&path, None).unwrap().ok);
}

#[test]
fn iso_split_volumes() {
    let tmp = TempDir::new().unwrap();
    let mut bytes = build_joliet_iso();
    bytes.resize(200_000, 0); // pad so both volumes hold real data
    let split = 100_000;
    std::fs::write(tmp.path().join("disc.iso.001"), &bytes[..split]).unwrap();
    std::fs::write(tmp.path().join("disc.iso.002"), &bytes[split..]).unwrap();
    let first = tmp.path().join("disc.iso.001");
    let info = list_archive(&first, None).unwrap();
    assert_eq!(info.format, ArchiveFormat::Iso);
    assert_eq!(info.entries.len(), 4);
    let dest = tmp.path().join("out");
    let mut p = noop_progress();
    let mut c = noop_conflict();
    let rep = extract(&first, &extract_opts(&dest), &mut p, &mut c).unwrap();
    assert_eq!(rep.files_extracted, 3);
    assert_eq!(std::fs::read(dest.join("Hello World.txt")).unwrap(), b"Hello from ISO!");

    // Delete-source-after must not claim the split volumes were
    // deleted when only the joined temp file would be removed.
    let dest2 = tmp.path().join("out2");
    let mut o = extract_opts(&dest2);
    o.delete_source_after = true;
    let rep = extract(&first, &o, &mut p, &mut c).unwrap();
    assert!(!rep.source_deleted);
    assert!(tmp.path().join("disc.iso.001").exists());
    assert!(tmp.path().join("disc.iso.002").exists());
}
