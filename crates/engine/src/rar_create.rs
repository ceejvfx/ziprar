//! RAR archive creation through the user's own RARLAB Rar tool.
//!
//! RAR compression is RARLAB-proprietary: the UnRAR license forbids
//! using UnRAR code to create RAR archives, and ZipRAR ships no RAR
//! compressor of its own. Like other archivers that offer RAR
//! creation, ZipRAR drives the Rar command-line tool (`rar.exe` /
//! `rar`) from RARLAB. ZipRAR never bundles or redistributes Rar;
//! when the user asks, setup (or the app) downloads the official
//! Rar installer from rarlab.com and runs it — Rar stays RARLAB's
//! product, installed by the user.
//!
//! Creation stages the source files in a temp directory (hard links
//! where possible, copies otherwise) so the archive-internal names
//! match the engine's usual layout exactly, then runs:
//!
//! ```text
//! rar a -m<level> [-s] [-rr3p] [-v<size>k] [-hp<pw>|-p<pw>] [-z<file>] -y <out.rar> @<listfile>
//! ```
//!
//! Progress is parsed from Rar's console output (percent lines and
//! "Adding ..." lines). Cancelling kills the Rar process and removes
//! partial output. Pausing is not supported for RAR creation (Rar
//! offers no pause), so the pause flag is ignored here.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;

use crate::error::{EngineError, Result};
use crate::types::{CreateOptions, ProgressCb};
use crate::util::{make_temp_dir, ProgressTracker};

/// Pick the newest `winrar-x64-<digits>.exe` file name mentioned
/// in RARLAB's download page HTML. Used to resolve the official
/// Rar installer URL at download time (ZipRAR never bundles Rar;
/// setup or the app downloads the installer from rarlab.com).
pub fn latest_rar_x64_installer_name(html: &str) -> Option<String> {
    let needle = "winrar-x64-";
    let mut best: Option<(u64, String)> = None;
    let mut rest = html;
    while let Some(pos) = rest.find(needle) {
        let tail = &rest[pos + needle.len()..];
        let digits: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() && tail[digits.len()..].starts_with(".exe") {
            if let Ok(n) = digits.parse::<u64>() {
                if best.as_ref().map(|(b, _)| n > *b).unwrap_or(true) {
                    best = Some((n, format!("winrar-x64-{}.exe", digits)));
                }
            }
        }
        rest = &rest[pos + needle.len()..];
    }
    best.map(|(_, name)| name)
}

/// Information about a detected Rar tool.
#[derive(Debug, Clone)]
pub struct RarToolInfo {
    pub path: PathBuf,
    pub version: Option<String>,
}

/// Candidate locations for the Rar tool, in priority order.
///
/// `custom` (the user's Settings choice) wins when set. On Windows
/// the WinRAR install folders are checked, then `PATH`. On Linux
/// `PATH` and the usual install dirs are checked.
pub fn rar_candidates(custom: Option<&Path>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    if let Some(c) = custom {
        if !c.as_os_str().is_empty() {
            out.push(c.to_path_buf());
        }
    }
    if let Ok(env_path) = std::env::var("ZIPRAR_RAR_TOOL") {
        if !env_path.is_empty() {
            out.push(PathBuf::from(env_path));
        }
    }
    #[cfg(windows)]
    {
        for var in ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"] {
            if let Ok(base) = std::env::var(var) {
                out.push(PathBuf::from(base).join("WinRAR").join("Rar.exe"));
            }
        }
        out.push(PathBuf::from(r"C:\Program Files\WinRAR\Rar.exe"));
        out.push(PathBuf::from(r"C:\Program Files (x86)\WinRAR\Rar.exe"));
    }
    #[cfg(not(windows))]
    {
        out.push(PathBuf::from("/usr/bin/rar"));
        out.push(PathBuf::from("/usr/local/bin/rar"));
        out.push(PathBuf::from("/opt/rar/rar"));
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            #[cfg(windows)]
            {
                out.push(dir.join("Rar.exe"));
                out.push(dir.join("rar.exe"));
            }
            #[cfg(not(windows))]
            {
                out.push(dir.join("rar"));
            }
        }
    }
    out
}

/// Find a usable Rar tool. A custom path that is set but missing is
/// an error (the user pointed at it explicitly); with no custom
/// path, the first existing candidate wins.
pub fn find_rar_tool(custom: Option<&Path>) -> Result<PathBuf> {
    if let Some(c) = custom {
        if !c.as_os_str().is_empty() {
            if c.is_file() {
                return Ok(c.to_path_buf());
            }
            return Err(EngineError::RarToolNotFound(format!(
                "the Rar tool path set in Settings does not exist: {}",
                c.display()
            )));
        }
    }
    for cand in rar_candidates(None) {
        if cand.is_file() {
            return Ok(cand);
        }
    }
    Err(EngineError::RarToolNotFound(
        "RARLAB's Rar tool (rar.exe) was not found on this PC".to_string(),
    ))
}

/// Detect the Rar tool and read its version banner (best effort).
pub fn rar_tool_info(custom: Option<&Path>) -> Option<RarToolInfo> {
    let path = find_rar_tool(custom).ok()?;
    let version = rar_tool_version(&path);
    Some(RarToolInfo { path, version })
}

/// Run `rar` with no arguments and parse the version from its banner
/// (e.g. "RAR 7.01   Copyright ..."). Returns `None` on any failure.
pub fn rar_tool_version(tool: &Path) -> Option<String> {
    let out = Command::new(tool).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    parse_rar_version(&text)
}

pub fn parse_rar_version(banner: &str) -> Option<String> {
    for line in banner.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("RAR ") {
            let ver: String = rest
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            if !ver.is_empty() {
                return Some(ver);
            }
        }
    }
    None
}

/// Map ZipRAR's 0..=9 level onto Rar's -m0..=-m5.
pub fn rar_level(level: u8) -> u8 {
    match level {
        0 => 0,
        1 | 2 => 1,
        3 | 4 => 2,
        5 | 6 => 3,
        7 | 8 => 4,
        _ => 5,
    }
}

/// Build the Rar argument list (without the program name). Pure and
/// unit-tested: `a -m<lvl> [-s] [-rr3p] [-v<kb>k] [-hp|-p] [-z] -y
/// <out> @<listfile>`.
pub fn build_rar_args(
    opts: &CreateOptions,
    out: &Path,
    listfile: &Path,
    comment_file: Option<&Path>,
) -> Vec<String> {
    let mut args: Vec<String> = vec!["a".to_string(), format!("-m{}", rar_level(opts.level))];
    if opts.solid {
        args.push("-s".to_string());
    }
    if opts.recovery_record {
        args.push("-rr3p".to_string());
    }
    if let Some(split) = opts.split_size {
        if split > 0 {
            let kb = (split / 1024).max(1);
            args.push(format!("-v{kb}k"));
        }
    }
    if let Some(pw) = &opts.password {
        if opts.encrypt_headers {
            args.push(format!("-hp{pw}"));
        } else {
            args.push(format!("-p{pw}"));
        }
    }
    if let Some(cf) = comment_file {
        args.push(format!("-z{}", cf.display()));
    }
    args.push("-y".to_string());
    args.push(out.display().to_string());
    args.push(format!("@{}", listfile.display()));
    args
}

/// One parsed progress event from Rar's console output.
#[derive(Debug, Clone, PartialEq)]
pub struct RarProgress {
    pub percent: Option<u8>,
    pub adding: Option<String>,
}

/// Parse one console line (already split on \r and \n) from Rar.
/// Recognizes percent markers ("  42%", "Adding x.txt   42%") and
/// "Adding <name>" lines.
pub fn parse_rar_progress_line(line: &str) -> Option<RarProgress> {
    let t = line.trim();
    if t.is_empty() {
        return None;
    }
    let mut percent: Option<u8> = None;
    // Find the last "NN%" in the line.
    let bytes = t.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let mut j = i;
            while j > 0 && bytes[j - 1].is_ascii_digit() {
                j -= 1;
            }
            if j < i {
                if let Ok(v) = t[j..i].parse::<u32>() {
                    if v <= 100 {
                        percent = Some(v as u8);
                    }
                }
            }
        }
        i += 1;
    }
    let mut adding: Option<String> = None;
    if let Some(rest) = t.strip_prefix("Adding ") {
        let name = rest
            .trim()
            .trim_end_matches("OK")
            .trim()
            .trim_end_matches(|c: char| c == '%' || c.is_ascii_digit())
            .trim()
            .to_string();
        if !name.is_empty() {
            adding = Some(name);
        }
    }
    if percent.is_none() && adding.is_none() {
        return None;
    }
    Some(RarProgress { percent, adding })
}

/// Create a RAR archive with the user's Rar tool.
///
/// Returns `(files_added, bytes_in, volumes, bytes_out)`; `volumes`
/// is empty for a single-volume archive.
pub fn create_rar(
    pairs: &[(PathBuf, String)],
    extra_entries: &[(String, Vec<u8>)],
    out: &Path,
    opts: &CreateOptions,
    tracker: &mut ProgressTracker,
    progress: &mut ProgressCb,
) -> Result<(usize, u64, Vec<PathBuf>, u64)> {
    let tool = find_rar_tool(opts.rar_tool.as_deref())?;

    let out_abs = absolute(out)?;
    let parent = out_abs
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    std::fs::create_dir_all(&parent)?;

    // Rar appends to an existing archive; start clean so the result
    // is exactly the requested set.
    remove_existing_outputs(&out_abs);

    // Stage files so archive-internal names match `pairs` exactly.
    let stage = make_temp_dir("rarstage")?;
    let result = create_rar_inner(&tool, pairs, extra_entries, &out_abs, opts, &stage, tracker, progress);
    let _ = std::fs::remove_dir_all(&stage);
    result
}

fn create_rar_inner(
    tool: &Path,
    pairs: &[(PathBuf, String)],
    extra_entries: &[(String, Vec<u8>)],
    out_abs: &Path,
    opts: &CreateOptions,
    stage: &Path,
    tracker: &mut ProgressTracker,
    progress: &mut ProgressCb,
) -> Result<(usize, u64, Vec<PathBuf>, u64)> {
    let mut list_entries: Vec<String> = Vec::new();
    let mut files_added = 0usize;
    let mut bytes_in = 0u64;

    for (src, arc_name) in pairs {
        let rel = crate::util::sanitize_entry_path(arc_name)
            .ok_or_else(|| EngineError::invalid(format!("unsafe archive name: {arc_name}")))?;
        let dest = stage.join(&rel);
        if src.is_dir() {
            std::fs::create_dir_all(&dest)?;
            list_entries.push(path_for_list(&rel, true));
        } else if src.is_file() {
            if let Some(p) = dest.parent() {
                std::fs::create_dir_all(p)?;
            }
            if std::fs::hard_link(src, &dest).is_err() {
                std::fs::copy(src, &dest)?;
            }
            bytes_in += std::fs::metadata(src).map(|m| m.len()).unwrap_or(0);
            files_added += 1;
            list_entries.push(path_for_list(&rel, false));
        }
    }
    for (name, bytes) in extra_entries {
        let rel = crate::util::sanitize_entry_path(name)
            .ok_or_else(|| EngineError::invalid(format!("unsafe archive name: {name}")))?;
        let dest = stage.join(&rel);
        if let Some(p) = dest.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::write(&dest, bytes)?;
        bytes_in += bytes.len() as u64;
        files_added += 1;
        list_entries.push(path_for_list(&rel, false));
    }
    if list_entries.is_empty() {
        return Err(EngineError::invalid("nothing to add to the RAR archive"));
    }

    let list_dir = make_temp_dir("rarlist")?;
    let listfile = list_dir.join("files.txt");
    std::fs::write(&listfile, list_entries.join("\n"))?;

    let comment_file = match &opts.comment {
        Some(c) if !c.is_empty() => {
            let cf = list_dir.join("comment.txt");
            std::fs::write(&cf, c)?;
            Some(cf)
        }
        _ => None,
    };

    let args = build_rar_args(opts, out_abs, &listfile, comment_file.as_deref());
    let run = run_rar(tool, &args, stage, opts, tracker, progress);
    let _ = std::fs::remove_dir_all(&list_dir);
    run?;

    let volumes = collect_volumes(out_abs);
    let bytes_out: u64 = if volumes.is_empty() {
        std::fs::metadata(out_abs).map(|m| m.len()).unwrap_or(0)
    } else {
        volumes
            .iter()
            .filter_map(|v| std::fs::metadata(v).ok())
            .map(|m| m.len())
            .sum()
    };
    if bytes_out == 0 {
        return Err(EngineError::other(
            "Rar finished but produced no archive file",
        ));
    }
    Ok((files_added, bytes_in, volumes, bytes_out))
}

fn path_for_list(rel: &Path, is_dir: bool) -> String {
    let mut s = rel.to_string_lossy().to_string();
    #[cfg(windows)]
    {
        s = s.replace('/', "\\");
    }
    if is_dir {
        #[cfg(windows)]
        s.push('\\');
        #[cfg(not(windows))]
        s.push('/');
    }
    s
}

fn absolute(p: &Path) -> Result<PathBuf> {
    if p.is_absolute() {
        Ok(p.to_path_buf())
    } else {
        Ok(std::env::current_dir()?.join(p))
    }
}

/// Remove a previous archive (and its volumes) at the output path so
/// Rar starts from scratch instead of appending.
fn remove_existing_outputs(out_abs: &Path) {
    let _ = std::fs::remove_file(out_abs);
    for v in collect_volumes(out_abs) {
        let _ = std::fs::remove_file(v);
    }
    // Rar appends ".rar" when the name has another extension.
    let with_rar = PathBuf::from(format!("{}.rar", out_abs.display()));
    if with_rar != out_abs {
        let _ = std::fs::remove_file(with_rar);
    }
}

/// Find volume files Rar produced for `out_abs`
/// (`<stem>.part1.rar`, `<stem>.part01.rar`, ...). Empty when the
/// archive is a single file.
pub fn collect_volumes(out_abs: &Path) -> Vec<PathBuf> {
    let parent = match out_abs.parent() {
        Some(p) => p.to_path_buf(),
        None => return Vec::new(),
    };
    let stem = out_abs
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let mut vols: Vec<(u32, PathBuf)> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&parent) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if let Some(n) = volume_number(&name, &stem) {
                vols.push((n, e.path()));
            }
        }
    }
    vols.sort_by_key(|(n, _)| *n);
    vols.into_iter().map(|(_, p)| p).collect()
}

fn volume_number(name: &str, stem: &str) -> Option<u32> {
    let lower = name.to_lowercase();
    let prefix = format!("{}.part", stem.to_lowercase());
    let rest = lower.strip_prefix(&prefix)?;
    let num = rest.strip_suffix(".rar")?;
    if num.is_empty() || !num.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    num.parse::<u32>().ok()
}

fn run_rar(
    tool: &Path,
    args: &[String],
    cwd: &Path,
    opts: &CreateOptions,
    tracker: &mut ProgressTracker,
    progress: &mut ProgressCb,
) -> Result<()> {
    let mut child = Command::new(tool)
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| EngineError::other(format!("could not start Rar ({}): {e}", tool.display())))?;

    let mut stdout = child.stdout.take().expect("stdout piped");
    let mut stderr = child.stderr.take().expect("stderr piped");
    // Read stderr on a thread but never block on it indefinitely: a
    // killed Rar may leave grandchildren holding the pipe open.
    let (stderr_tx, stderr_rx) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        let mut buf = String::new();
        let _ = stderr.read_to_string(&mut buf);
        let _ = stderr_tx.send(buf);
    });

    let total = tracker_total(tracker);
    let mut tail: Vec<String> = Vec::new();
    let mut buf = [0u8; 4096];
    let mut pending = String::new();
    let mut cancelled = false;
    loop {
        if opts.cancelled.load(Ordering::Relaxed) {
            cancelled = true;
            let _ = child.kill();
            break;
        }
        match stdout.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                pending.push_str(&String::from_utf8_lossy(&buf[..n]));
                // Rar separates progress updates with \r and lines with \n.
                while let Some(pos) = pending.find(['\r', '\n']) {
                    let line: String = pending.drain(..=pos).collect();
                    let line = line.trim_end_matches(['\r', '\n']).to_string();
                    if !line.trim().is_empty() {
                        tail.push(line.clone());
                        if tail.len() > 12 {
                            tail.remove(0);
                        }
                    }
                    if let Some(ev) = parse_rar_progress_line(&line) {
                        if let Some(name) = ev.adding {
                            tracker.set_current(&name);
                        }
                        if let Some(pct) = ev.percent {
                            if total > 0 {
                                let target = total * pct as u64 / 100;
                                let done = tracker_done(tracker);
                                if target > done {
                                    tracker.add_bytes(target - done);
                                }
                            }
                        }
                        match tracker.emit(progress) {
                            Ok(()) => {}
                            Err(EngineError::Cancelled) => {
                                cancelled = true;
                                let _ = child.kill();
                                break;
                            }
                            Err(e) => return Err(e),
                        }
                    }
                }
                if cancelled {
                    break;
                }
            }
            Err(e) => return Err(EngineError::Io(e)),
        }
    }

    let status = child.wait()?;
    let stderr_text = stderr_rx
        .recv_timeout(std::time::Duration::from_millis(300))
        .unwrap_or_default();
    if cancelled || opts.cancelled.load(Ordering::Relaxed) {
        return Err(EngineError::Cancelled);
    }
    let code = status.code().unwrap_or(-1);
    // Rar exit codes: 0 = success, 1 = warning (non-fatal, archive
    // still produced), 2+ = fatal errors.
    if code == 0 || code == 1 {
        if total > 0 {
            let done = tracker_done(tracker);
            if done < total {
                tracker.add_bytes(total - done);
            }
        }
        let _ = tracker.emit(progress);
        return Ok(());
    }
    let mut detail = tail.join(" | ");
    if !stderr_text.trim().is_empty() {
        if !detail.is_empty() {
            detail.push_str(" | ");
        }
        detail.push_str(stderr_text.trim());
    }
    Err(EngineError::other(format!(
        "Rar failed with exit code {code}: {detail}"
    )))
}

fn tracker_total(t: &ProgressTracker) -> u64 {
    t.total_bytes
}

fn tracker_done(t: &ProgressTracker) -> u64 {
    t.done_bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Control, CreateFormat, Progress};

    fn opts() -> CreateOptions {
        CreateOptions {
            format: CreateFormat::Rar,
            ..Default::default()
        }
    }

    #[test]
    fn level_mapping() {
        assert_eq!(rar_level(0), 0);
        assert_eq!(rar_level(1), 1);
        assert_eq!(rar_level(4), 2);
        assert_eq!(rar_level(6), 3);
        assert_eq!(rar_level(8), 4);
        assert_eq!(rar_level(9), 5);
    }

    #[test]
    fn args_basic() {
        let args = build_rar_args(
            &opts(),
            Path::new("/tmp/out.rar"),
            Path::new("/tmp/list.txt"),
            None,
        );
        assert_eq!(
            args,
            vec!["a", "-m3", "-y", "/tmp/out.rar", "@/tmp/list.txt"]
        );
    }

    #[test]
    fn args_full() {
        let mut o = opts();
        o.level = 9;
        o.solid = true;
        o.recovery_record = true;
        o.split_size = Some(10 * 1024 * 1024);
        o.password = Some("secret".to_string());
        o.encrypt_headers = true;
        let args = build_rar_args(
            &o,
            Path::new("/tmp/out.rar"),
            Path::new("/tmp/list.txt"),
            Some(Path::new("/tmp/comment.txt")),
        );
        assert!(args.contains(&"-m5".to_string()));
        assert!(args.contains(&"-s".to_string()));
        assert!(args.contains(&"-rr3p".to_string()));
        assert!(args.contains(&"-v10240k".to_string()));
        assert!(args.contains(&"-hpsecret".to_string()));
        assert!(args.contains(&"-z/tmp/comment.txt".to_string()));
    }

    #[test]
    fn args_password_without_header_encryption() {
        let mut o = opts();
        o.password = Some("pw".to_string());
        o.encrypt_headers = false;
        let args = build_rar_args(&o, Path::new("o.rar"), Path::new("l.txt"), None);
        assert!(args.contains(&"-ppw".to_string()));
        assert!(!args.iter().any(|a| a.starts_with("-hp")));
    }

    #[test]
    fn progress_parsing() {
        assert_eq!(
            parse_rar_progress_line("  42%"),
            Some(RarProgress { percent: Some(42), adding: None })
        );
        let ev = parse_rar_progress_line("Adding photos/img1.jpg   73%").unwrap();
        assert_eq!(ev.percent, Some(73));
        assert_eq!(ev.adding.as_deref(), Some("photos/img1.jpg"));
        assert_eq!(
            parse_rar_progress_line("Adding readme.txt").unwrap().adding.as_deref(),
            Some("readme.txt")
        );
        assert!(parse_rar_progress_line("Creating archive out.rar").is_none());
        assert!(parse_rar_progress_line("").is_none());
        assert!(parse_rar_progress_line(" 150%").is_none());
    }

    #[test]
    fn version_parsing() {
        assert_eq!(
            parse_rar_version("RAR 7.01   Copyright (c) 1993-2024 Alexander Roshal"),
            Some("7.01".to_string())
        );
        assert_eq!(parse_rar_version("UNRAR 6.24 freeware"), None);
    }

    #[test]
    fn volume_numbers() {
        assert_eq!(volume_number("out.part1.rar", "out"), Some(1));
        assert_eq!(volume_number("out.part12.rar", "out"), Some(12));
        assert_eq!(volume_number("out.part01.rar", "out"), Some(1));
        assert_eq!(volume_number("out.rar", "out"), None);
        assert_eq!(volume_number("other.part1.rar", "out"), None);
        assert_eq!(volume_number("out.part1.zip", "out"), None);
    }

    #[test]
    fn picks_newest_x64_installer_from_download_page() {
        let html = r#"<a href="rar/winrar-x64-701.exe">old</a>
                      <a href="rar/winrar-x64-723.exe">new</a>
                      <a href="rar/winrar-x64-720.exe">mid</a>
                      <a href="rar/winrar-arm64-730b2.exe">beta arm</a>
                      <a href="rar/winrar-x64-723.exe">dup</a>"#;
        assert_eq!(
            latest_rar_x64_installer_name(html).as_deref(),
            Some("winrar-x64-723.exe")
        );
    }

    #[test]
    fn installer_name_ignores_non_numeric_and_missing() {
        assert_eq!(latest_rar_x64_installer_name("<p>no links</p>"), None);
        assert_eq!(
            latest_rar_x64_installer_name("winrar-x64-abc.exe winrar-x64-.exe"),
            None
        );
    }

    #[test]
    fn missing_custom_tool_errors() {
        let missing = PathBuf::from("/definitely/not/here/rar.exe");
        match find_rar_tool(Some(&missing)) {
            Err(EngineError::RarToolNotFound(_)) => {}
            other => panic!("expected RarToolNotFound, got {other:?}"),
        }
    }

    /// Write a fake `rar` shell script that records its arguments,
    /// prints Rar-like progress, and produces the archive (or volumes
    /// when -v is passed). Unix-only; engine CI runs on Linux.
    #[cfg(unix)]
    fn fake_rar(dir: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let script = dir.join("rar");
        let body = r#"#!/bin/sh
# args: a [switches] <archive> @listfile
echo "$@" > "$(dirname "$0")/args.txt"
archive=""
split=""
for a in "$@"; do
  case "$a" in
    -v*) split=1 ;;
    @*) ;;
    -*) ;;
    a) ;;
    *) archive="$a" ;;
  esac
done
echo "Creating archive $archive"
echo "Adding hello.txt   50%"
printf '\r  75%%'
echo ""
echo "Adding sub/data.bin   100%"
if [ -n "$split" ]; then
  base=$(echo "$archive" | sed 's/\.rar$//')
  printf 'Rar!part1' > "$base.part1.rar"
  printf 'part2' > "$base.part2.rar"
else
  printf 'Rar!fake-archive' > "$archive"
fi
exit 0
"#;
        std::fs::write(&script, body).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        script
    }

    #[cfg(unix)]
    #[test]
    fn create_with_fake_rar() {
        let dir = make_temp_dir("faketest").unwrap();
        let tool = fake_rar(&dir);
        let src = dir.join("hello.txt");
        std::fs::write(&src, b"hello rar").unwrap();
        let sub = dir.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("data.bin"), b"0123456789").unwrap();

        let out = dir.join("out.rar");
        let mut o = opts();
        o.rar_tool = Some(tool.clone());
        o.password = Some("pw".to_string());
        o.encrypt_headers = true;
        o.solid = true;

        let pairs = vec![
            (src.clone(), "hello.txt".to_string()),
            (sub.join("data.bin"), "sub/data.bin".to_string()),
        ];
        let mut tracker = ProgressTracker::new(19, 2, o.paused.clone(), o.cancelled.clone());
        let mut percents: Vec<u64> = Vec::new();
        let mut cb = |p: Progress| {
            percents.push(p.done_bytes);
            Control::Continue
        };
        let (files, bytes_in, volumes, bytes_out) =
            create_rar(&pairs, &[], &out, &o, &mut tracker, &mut cb).unwrap();
        assert_eq!(files, 2);
        assert_eq!(bytes_in, 19);
        assert!(volumes.is_empty());
        assert!(bytes_out > 0);
        assert!(out.exists());
        // Progress advanced via parsed percents.
        assert!(percents.iter().any(|&d| d > 0));
        // Switches reached the tool.
        let recorded = std::fs::read_to_string(dir.join("args.txt")).unwrap();
        assert!(recorded.contains("-hppw"), "args: {recorded}");
        assert!(recorded.contains("-s"), "args: {recorded}");
        assert!(recorded.contains("out.rar"), "args: {recorded}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn create_split_with_fake_rar() {
        let dir = make_temp_dir("fakesplit").unwrap();
        let tool = fake_rar(&dir);
        let src = dir.join("a.txt");
        std::fs::write(&src, b"data").unwrap();
        let out = dir.join("split.rar");
        let mut o = opts();
        o.rar_tool = Some(tool);
        o.split_size = Some(1024);
        let pairs = vec![(src, "a.txt".to_string())];
        let mut tracker = ProgressTracker::new(4, 1, o.paused.clone(), o.cancelled.clone());
        let mut cb = |_p: Progress| Control::Continue;
        let (_f, _b, volumes, bytes_out) =
            create_rar(&pairs, &[], &out, &o, &mut tracker, &mut cb).unwrap();
        assert_eq!(volumes.len(), 2);
        assert!(volumes[0].ends_with("split.part1.rar"));
        assert!(volumes[1].ends_with("split.part2.rar"));
        assert_eq!(bytes_out, 9 + 5);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn create_cancel_kills_rar() {
        use std::os::unix::fs::PermissionsExt;
        let dir = make_temp_dir("fakecancel").unwrap();
        let script = dir.join("rar");
        std::fs::write(
            &script,
            "#!/bin/sh\necho 'Adding slow.bin   10%'\nsleep 30\n",
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let src = dir.join("slow.bin");
        std::fs::write(&src, b"x").unwrap();
        let out = dir.join("slow.rar");
        let mut o = opts();
        o.rar_tool = Some(script);
        o.cancelled
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let pairs = vec![(src, "slow.bin".to_string())];
        let mut tracker = ProgressTracker::new(1, 1, o.paused.clone(), o.cancelled.clone());
        let mut cb = |_p: Progress| Control::Continue;
        let started = std::time::Instant::now();
        let res = create_rar(&pairs, &[], &out, &o, &mut tracker, &mut cb);
        assert!(matches!(res, Err(EngineError::Cancelled)), "{res:?}");
        assert!(started.elapsed() < std::time::Duration::from_secs(10));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
