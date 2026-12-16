use crate::jobs::{self, ConflictDecision};
use crate::state::{now_secs, AppState, Recent, Settings};
use archiver_engine as engine;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Emitter, Manager, State};

fn err<T>(e: engine::EngineError) -> Result<T, String> {
    Err(e.to_string())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryDto {
    pub path: String,
    pub size: u64,
    pub packed_size: u64,
    pub is_dir: bool,
    pub modified: Option<i64>,
    pub method: String,
    pub encrypted: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveDto {
    pub format: String,
    pub entries: Vec<EntryDto>,
    pub comment: Option<String>,
    pub total_size: u64,
    pub total_packed: u64,
    pub path: String,
}

fn to_dto(info: engine::ArchiveInfo, path: &str) -> ArchiveDto {
    ArchiveDto {
        format: format!("{:?}", info.format),
        entries: info
            .entries
            .into_iter()
            .map(|e| EntryDto {
                path: e.path,
                size: e.size,
                packed_size: e.packed_size,
                is_dir: e.is_dir,
                modified: e.modified,
                method: e.method,
                encrypted: e.encrypted,
            })
            .collect(),
        comment: info.comment,
        total_size: info.total_size,
        total_packed: info.total_packed,
        path: path.to_string(),
    }
}

fn record_recent(state: &AppState, path: &str) {
    let name = Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string());
    let mut p = state.persist.lock().unwrap();
    p.recents.retain(|r| r.path != path);
    p.recents.insert(
        0,
        Recent {
            path: path.to_string(),
            name,
            last_opened: now_secs(),
        },
    );
    p.recents.truncate(30);
    drop(p);
    state.save();
}

#[tauri::command]
pub async fn open_archive(
    state: State<'_, AppState>,
    path: String,
    password: Option<String>,
) -> Result<ArchiveDto, String> {
    // Listing runs on a blocking thread so a huge archive never
    // freezes the window while its directory is read.
    let path2 = path.clone();
    let info = tauri::async_runtime::spawn_blocking(move || {
        engine::list_archive(Path::new(&path2), password.as_deref())
    })
    .await
    .map_err(|e| e.to_string())?;
    match info {
        Ok(info) => {
            record_recent(&state, &path);
            Ok(to_dto(info, &path))
        }
        Err(e) => err(e),
    }
}

#[tauri::command]
pub async fn pick_files(
    app: AppHandle,
    multiple: bool,
    directory: bool,
    save: Option<bool>,
    suggested_name: Option<String>,
) -> Result<Vec<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let dlg = app.dialog().file();
    if save.unwrap_or(false) {
        let mut d = dlg;
        if let Some(n) = suggested_name {
            d = d.set_file_name(n);
        }
        return Ok(match d.blocking_save_file() {
            Some(p) => vec![p.to_string()],
            None => vec![],
        });
    }
    if directory {
        return Ok(match dlg.blocking_pick_folder() {
            Some(p) => vec![p.to_string()],
            None => vec![],
        });
    }
    if multiple {
        Ok(dlg
            .blocking_pick_files()
            .unwrap_or_default()
            .iter()
            .map(|p| p.to_string())
            .collect())
    } else {
        Ok(match dlg.blocking_pick_file() {
            Some(p) => vec![p.to_string()],
            None => vec![],
        })
    }
}

fn threads_for(state: &AppState) -> usize {
    let p = state.persist.lock().unwrap();
    match p.settings.cpu_limit.as_str() {
        "low" => 1,
        "high" => 0,
        _ => 2,
    }
}

#[tauri::command]
pub fn extract(
    app: AppHandle,
    state: State<AppState>,
    path: String,
    dest: String,
    selection: Option<Vec<String>>,
    password: Option<String>,
    conflict: String,
    smart: bool,
    low_space: bool,
    keep_zip: bool,
    delete_source: bool,
    rescue: bool,
) -> Result<String, String> {
    // An empty selection from the UI means "extract everything";
    // the engine reads Some(empty) as "extract nothing".
    let selection = selection.filter(|v| !v.is_empty());
    let (job_id, ctl) = state.jobs.new_job();
    let threads = threads_for(&state);
    let data_dir = state.data_dir.clone();
    let policy = match conflict.as_str() {
        "replace" => engine::ConflictPolicy::Replace,
        "skip" => engine::ConflictPolicy::Skip,
        "rename" => engine::ConflictPolicy::Rename,
        _ => engine::ConflictPolicy::Ask,
    };
    let app2 = app.clone();
    let jid = job_id.clone();
    std::thread::spawn(move || {
        jobs::save_pending(
            &data_dir,
            &jobs::PendingJob {
                kind: "extract".into(),
                archive: path.clone(),
                dest: dest.clone(),
                done_entries: vec![],
                started: now_secs(),
            },
        );
        let opts = engine::ExtractOptions {
            dest: PathBuf::from(&dest),
            selection,
            password,
            conflict: policy,
            smart_extract: smart,
            low_space,
            keep_zip,
            delete_source_after: delete_source,
            rescue,
            threads,
            paused: ctl.paused.clone(),
            cancelled: ctl.cancelled.clone(),
            resume_from: None,
            job_state_path: None,
        };
        let sizes: std::collections::HashMap<String, (u64, i64)> =
            engine::list_archive(Path::new(&path), opts.password.as_deref())
                .map(|info| {
                    info.entries
                        .iter()
                        .map(|e| (e.path.clone(), (e.size, e.modified.unwrap_or(0))))
                        .collect()
                })
                .unwrap_or_default();
        let ctl2 = ctl.clone();
        let mut progress_cb = |p: engine::Progress| {
            jobs::emit_progress(&app2, &jid, &p);
            if ctl2.cancelled.load(Ordering::Relaxed) {
                engine::Control::Cancel
            } else {
                engine::Control::Continue
            }
        };
        let mut conflict_cb = |existing: &Path| {
            let ex = existing.to_string_lossy().replace('\\', "/");
            let (ns, nm) = sizes
                .iter()
                .find(|(k, _)| ex.ends_with(k.as_str()))
                .map(|(_, v)| *v)
                .unwrap_or((0, 0));
            match jobs::ask_conflict(&app2, &jid, &ctl, existing, ns, nm) {
                ConflictDecision::Replace => engine::ConflictDecision::Replace,
                ConflictDecision::Skip => engine::ConflictDecision::Skip,
                ConflictDecision::Rename => engine::ConflictDecision::Rename,
                ConflictDecision::ReplaceAll => engine::ConflictDecision::ReplaceAll,
                ConflictDecision::SkipAll => engine::ConflictDecision::SkipAll,
                ConflictDecision::RenameAll => engine::ConflictDecision::RenameAll,
            }
        };
        let result = engine::extract(Path::new(&path), &opts, &mut progress_cb, &mut conflict_cb);
        jobs::clear_taskbar(&app2);
        match result {
            Ok(report) => {
                jobs::clear_pending(&data_dir);
                if let Some(st) = app2.try_state::<AppState>() {
                    let mut p = st.persist.lock().unwrap();
                    p.stats.space_saved_bytes += report.space_saved_bytes;
                    p.stats.files_extracted += report.files_extracted as u64;
                    p.stats.bytes_extracted += report.bytes_written;
                    drop(p);
                    st.save();
                }
                let _ = app2.emit(
                    "job-done",
                    serde_json::json!({
                        "jobId": jid, "ok": true,
                        "report": {
                            "filesExtracted": report.files_extracted,
                            "bytesWritten": report.bytes_written,
                            "skipped": report.skipped,
                            "failed": report.failed.iter().map(|(a,b)| serde_json::json!({"entry":a,"error":b})).collect::<Vec<_>>(),
                            "spaceSavedBytes": report.space_saved_bytes,
                            "dest": dest,
                        }
                    }),
                );
            }
            Err(e) => {
                let _ = app2.emit(
                    "job-done",
                    serde_json::json!({"jobId": jid, "ok": false, "error": e.to_string()}),
                );
            }
        }
        if let Some(st) = app2.try_state::<AppState>() {
            st.jobs.finish(&jid);
        }
    });
    Ok(job_id)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RarToolDto {
    pub found: bool,
    pub path: String,
    pub version: Option<String>,
    /// The path saved in Settings ("" = auto-detect).
    pub custom_path: String,
}

/// Report whether RARLAB's Rar tool is available for RAR creation.
#[tauri::command]
pub fn rar_tool_status(state: State<AppState>) -> RarToolDto {
    let custom = {
        let p = state.persist.lock().unwrap();
        p.settings.rar_tool_path.clone()
    };
    let custom_opt = if custom.trim().is_empty() {
        None
    } else {
        Some(PathBuf::from(custom.trim()))
    };
    match engine::rar_tool_info(custom_opt.as_deref()) {
        Some(info) => RarToolDto {
            found: true,
            path: info.path.display().to_string(),
            version: info.version,
            custom_path: custom,
        },
        None => RarToolDto {
            found: false,
            path: String::new(),
            version: None,
            custom_path: custom,
        },
    }
}

/// Save the user's Rar tool path ("" = auto-detect) and return the
/// refreshed status.
#[tauri::command]
pub fn set_rar_tool_path(state: State<AppState>, path: String) -> RarToolDto {
    {
        let mut p = state.persist.lock().unwrap();
        p.settings.rar_tool_path = path.trim().to_string();
    }
    state.save();
    rar_tool_status(state)
}

#[tauri::command]
pub fn create_archive(
    app: AppHandle,
    state: State<AppState>,
    sources: Vec<String>,
    out: String,
    format: String,
    level: u8,
    password: Option<String>,
    split_size: Option<u64>,
    comment: Option<String>,
    verify: bool,
    manifest: bool,
    solid: Option<bool>,
    recovery_record: Option<bool>,
    encrypt_headers: Option<bool>,
) -> Result<String, String> {
    let (job_id, ctl) = state.jobs.new_job();
    let threads = threads_for(&state);
    let rar_tool = {
        let p = state.persist.lock().unwrap();
        let c = p.settings.rar_tool_path.trim().to_string();
        if c.is_empty() {
            None
        } else {
            Some(PathBuf::from(c))
        }
    };
    let app2 = app.clone();
    let jid = job_id.clone();
    std::thread::spawn(move || {
        let opts = engine::CreateOptions {
            format: match format.as_str() {
                "7z" => engine::CreateFormat::SevenZ,
                "rar" => engine::CreateFormat::Rar,
                _ => engine::CreateFormat::Zip,
            },
            level,
            password,
            split_size,
            comment,
            verify_after: verify,
            manifest_sidecar: manifest,
            rar_tool,
            solid: solid.unwrap_or(false),
            recovery_record: recovery_record.unwrap_or(false),
            encrypt_headers: encrypt_headers.unwrap_or(true),
            threads,
            paused: ctl.paused.clone(),
            cancelled: ctl.cancelled.clone(),
        };
        let srcs: Vec<PathBuf> = sources.iter().map(PathBuf::from).collect();
        let ctl2 = ctl.clone();
        let mut progress_cb = |p: engine::Progress| {
            jobs::emit_progress(&app2, &jid, &p);
            if ctl2.cancelled.load(Ordering::Relaxed) {
                engine::Control::Cancel
            } else {
                engine::Control::Continue
            }
        };
        let result = engine::create_archive(&srcs, Path::new(&out), &opts, &mut progress_cb);
        jobs::clear_taskbar(&app2);
        match result {
            Ok(report) => {
                if let Some(st) = app2.try_state::<AppState>() {
                    let mut p = st.persist.lock().unwrap();
                    p.stats.archives_created += 1;
                    p.stats.space_saved_bytes += report.bytes_in.saturating_sub(report.bytes_out);
                    drop(p);
                    st.save();
                    record_recent(&st, &out);
                }
                let _ = app2.emit(
                    "job-done",
                    serde_json::json!({
                        "jobId": jid, "ok": true,
                        "report": {
                            "archiveBytes": report.bytes_out,
                            "totalInputBytes": report.bytes_in,
                            "files": report.files_added,
                            "verified": report.verified,
                            "out": out,
                        }
                    }),
                );
            }
            Err(e) => {
                let _ = app2.emit(
                    "job-done",
                    serde_json::json!({"jobId": jid, "ok": false, "error": e.to_string()}),
                );
            }
        }
        if let Some(st) = app2.try_state::<AppState>() {
            st.jobs.finish(&jid);
        }
    });
    Ok(job_id)
}

#[tauri::command]
pub fn job_pause(state: State<AppState>, job_id: String) {
    if let Some(c) = state.jobs.control(&job_id) {
        c.paused.store(true, Ordering::Relaxed);
    }
}

#[tauri::command]
pub fn job_resume(state: State<AppState>, job_id: String) {
    if let Some(c) = state.jobs.control(&job_id) {
        c.paused.store(false, Ordering::Relaxed);
    }
}

#[tauri::command]
pub fn job_cancel(state: State<AppState>, job_id: String) {
    if let Some(c) = state.jobs.control(&job_id) {
        c.cancelled.store(true, Ordering::Relaxed);
        c.paused.store(false, Ordering::Relaxed);
    }
}

#[tauri::command]
pub fn conflict_decide(state: State<AppState>, job_id: String, decision: String, apply_all: bool) {
    if let Some(c) = state.jobs.control(&job_id) {
        let d = match (decision.as_str(), apply_all) {
            ("replace", true) => ConflictDecision::ReplaceAll,
            ("replace", false) => ConflictDecision::Replace,
            ("skip", true) => ConflictDecision::SkipAll,
            ("skip", false) => ConflictDecision::Skip,
            (_, true) => ConflictDecision::RenameAll,
            (_, false) => ConflictDecision::Rename,
        };
        let _ = c.conflict_tx.send(d);
    }
}

#[tauri::command]
pub async fn test_archive(path: String, password: Option<String>) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        match engine::test_archive(Path::new(&path), password.as_deref()) {
            Ok(r) => Ok(serde_json::json!({
                "ok": r.ok,
                "entriesTested": r.entries_tested,
                "failures": r.failures.iter().map(|(a,b)| serde_json::json!({"entry":a,"error":b})).collect::<Vec<_>>()
            })),
            Err(e) => err(e),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn delete_entries(
    path: String,
    entries: Vec<String>,
    password: Option<String>,
) -> Result<bool, String> {
    match engine::delete_entries(Path::new(&path), &entries, password.as_deref()) {
        Ok(()) => Ok(true),
        Err(e) => err(e),
    }
}

#[tauri::command]
pub fn convert_archive(
    app: AppHandle,
    state: State<AppState>,
    path: String,
    out_format: String,
    out_path: String,
    password: Option<String>,
) -> Result<String, String> {
    let (job_id, ctl) = state.jobs.new_job();
    let app2 = app.clone();
    let jid = job_id.clone();
    std::thread::spawn(move || {
        let fmt = match out_format.as_str() {
            "7z" => engine::CreateFormat::SevenZ,
            "rar" => engine::CreateFormat::Rar,
            _ => engine::CreateFormat::Zip,
        };
        let ctl2 = ctl.clone();
        let mut progress_cb = |p: engine::Progress| {
            jobs::emit_progress(&app2, &jid, &p);
            if ctl2.cancelled.load(Ordering::Relaxed) {
                engine::Control::Cancel
            } else {
                engine::Control::Continue
            }
        };
        let rar_tool = {
            let p = app2
                .try_state::<AppState>()
                .map(|st| st.persist.lock().unwrap().settings.rar_tool_path.clone())
                .unwrap_or_default();
            if p.trim().is_empty() {
                None
            } else {
                Some(PathBuf::from(p.trim()))
            }
        };
        let result = engine::convert_archive(
            Path::new(&path),
            fmt,
            Path::new(&out_path),
            password.as_deref(),
            rar_tool.as_deref(),
            &mut progress_cb,
        );
        jobs::clear_taskbar(&app2);
        match result {
            Ok(report) => {
                let _ = app2.emit(
                    "job-done",
                    serde_json::json!({"jobId": jid, "ok": true, "report": {"out": out_path, "archiveBytes": report.bytes_out}}),
                );
            }
            Err(e) => {
                let _ = app2.emit(
                    "job-done",
                    serde_json::json!({"jobId": jid, "ok": false, "error": e.to_string()}),
                );
            }
        }
        if let Some(st) = app2.try_state::<AppState>() {
            st.jobs.finish(&jid);
        }
    });
    Ok(job_id)
}

#[tauri::command]
pub fn repair_archive(path: String, out_path: String) -> Result<serde_json::Value, String> {
    match engine::repair_zip(Path::new(&path), Path::new(&out_path)) {
        Ok(r) => Ok(serde_json::json!({
            "recovered": r.entries_recovered, "failed": r.entries_failed, "bytesRecovered": r.bytes_recovered, "out": out_path
        })),
        Err(e) => err(e),
    }
}

#[tauri::command]
pub async fn read_entry_preview(
    path: String,
    entry: String,
    password: Option<String>,
) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || read_entry_preview_blocking(path, entry, password))
        .await
        .map_err(|e| e.to_string())?
}

fn read_entry_preview_blocking(
    path: String,
    entry: String,
    password: Option<String>,
) -> Result<serde_json::Value, String> {
    let lower = entry.to_lowercase();
    let is_image = [".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp"]
        .iter()
        .any(|x| lower.ends_with(x));
    let is_media = [".mp4", ".webm", ".mp3", ".wav", ".ogg", ".m4a", ".mov"]
        .iter()
        .any(|x| lower.ends_with(x));
    if is_media {
        return match engine::extract_entry_to_temp(Path::new(&path), &entry, password.as_deref()) {
            Ok(tmp) => Ok(serde_json::json!({"kind":"media","tempPath": tmp.to_string_lossy()})),
            Err(e) => err(e),
        };
    }
    match engine::read_entry_bytes(Path::new(&path), &entry, password.as_deref(), 4 * 1024 * 1024) {
        Ok(bytes) => {
            if is_image {
                use base64::Engine as _;
                let mime = if lower.ends_with(".png") {
                    "image/png"
                } else if lower.ends_with(".gif") {
                    "image/gif"
                } else if lower.ends_with(".webp") {
                    "image/webp"
                } else if lower.ends_with(".bmp") {
                    "image/bmp"
                } else {
                    "image/jpeg"
                };
                Ok(serde_json::json!({
                    "kind": "image",
                    "dataUrl": format!("data:{};base64,{}", mime, base64::engine::general_purpose::STANDARD.encode(&bytes))
                }))
            } else if let Ok(text) = String::from_utf8(bytes.clone()) {
                Ok(serde_json::json!({"kind":"text","text": text}))
            } else {
                Ok(serde_json::json!({"kind":"binary","size": bytes.len()}))
            }
        }
        Err(e) => err(e),
    }
}

#[tauri::command]
pub fn get_comment(path: String) -> Result<Option<String>, String> {
    engine::get_comment(Path::new(&path)).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_comment(path: String, comment: String) -> Result<bool, String> {
    engine::set_comment(Path::new(&path), &comment)
        .map(|_| true)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn checksum(path: String, algo: String) -> Result<String, String> {
    let a = if algo == "md5" {
        engine::ChecksumAlgo::Md5
    } else {
        engine::ChecksumAlgo::Sha256
    };
    engine::checksum_file(Path::new(&path), a).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn verify_checksum_file(path: String) -> Result<serde_json::Value, String> {
    match engine::verify_checksum_file(Path::new(&path)) {
        Ok(rows) => Ok(serde_json::json!(rows
            .iter()
            .map(|(f, ok, msg)| serde_json::json!({
                "file": f.to_string_lossy(), "ok": ok, "message": msg
            }))
            .collect::<Vec<_>>())),
        Err(e) => err(e),
    }
}

#[tauri::command]
pub fn dupe_scan(app: AppHandle, state: State<AppState>, paths: Vec<String>) -> Result<String, String> {
    let (job_id, ctl) = state.jobs.new_job();
    let app2 = app.clone();
    let jid = job_id.clone();
    std::thread::spawn(move || {
        let srcs: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
        let ctl2 = ctl.clone();
        let mut progress_cb = |p: engine::Progress| {
            jobs::emit_progress(&app2, &jid, &p);
            if ctl2.cancelled.load(Ordering::Relaxed) {
                engine::Control::Cancel
            } else {
                engine::Control::Continue
            }
        };
        let result = engine::dupe_scan(&srcs, &mut progress_cb);
        jobs::clear_taskbar(&app2);
        match result {
            Ok(r) => {
                let _ = app2.emit("job-done", serde_json::json!({"jobId": jid, "ok": true, "report": r}));
            }
            Err(e) => {
                let _ = app2.emit("job-done", serde_json::json!({"jobId": jid, "ok": false, "error": e.to_string()}));
            }
        }
        if let Some(st) = app2.try_state::<AppState>() {
            st.jobs.finish(&jid);
        }
    });
    Ok(job_id)
}

#[tauri::command]
pub fn search_archives(
    state: State<AppState>,
    query: String,
    scope: String,
    folder: Option<String>,
) -> Result<serde_json::Value, String> {
    let archives: Vec<PathBuf> = if scope == "folder" {
        let dir = folder.unwrap_or_default();
        let mut v = vec![];
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let p = e.path();
                if engine::detect_format(&p) != engine::ArchiveFormat::Unknown {
                    v.push(p);
                }
            }
        }
        v
    } else {
        let p = state.persist.lock().unwrap();
        p.recents.iter().map(|r| PathBuf::from(&r.path)).collect()
    };
    let hits = engine::search_in_archives(&archives, &query);
    Ok(serde_json::json!(hits
        .iter()
        .map(|h| serde_json::json!({"archive": h.archive.to_string_lossy(), "entry": h.entry}))
        .collect::<Vec<_>>()))
}

#[tauri::command]
pub fn benchmark() -> Result<serde_json::Value, String> {
    let r = engine::benchmark();
    Ok(serde_json::json!({
        "compressMbps": r.compress_mbps,
        "decompressMbps": r.decompress_mbps
    }))
}

#[tauri::command]
pub fn game_pack_create(
    app: AppHandle,
    state: State<AppState>,
    game_dir: String,
    save_dirs: Vec<String>,
    out: String,
    level: u8,
    password: Option<String>,
) -> Result<String, String> {
    let (job_id, ctl) = state.jobs.new_job();
    let app2 = app.clone();
    let jid = job_id.clone();
    std::thread::spawn(move || {
        let saves: Vec<PathBuf> = save_dirs.iter().map(PathBuf::from).collect();
        let opts = engine::CreateOptions {
            format: engine::CreateFormat::Zip,
            level,
            password,
            split_size: None,
            comment: Some("Game Pack by CJVFX".into()),
            verify_after: true,
            manifest_sidecar: false,
            rar_tool: None,
            solid: false,
            recovery_record: false,
            encrypt_headers: true,
            threads: 0,
            paused: ctl.paused.clone(),
            cancelled: ctl.cancelled.clone(),
        };
        let ctl2 = ctl.clone();
        let mut progress_cb = |p: engine::Progress| {
            jobs::emit_progress(&app2, &jid, &p);
            if ctl2.cancelled.load(Ordering::Relaxed) {
                engine::Control::Cancel
            } else {
                engine::Control::Continue
            }
        };
        let result = engine::game_pack_create(
            Path::new(&game_dir),
            &saves,
            Path::new(&out),
            &opts,
            &mut progress_cb,
        );
        jobs::clear_taskbar(&app2);
        match result {
            Ok(report) => {
                let _ = app2.emit("job-done", serde_json::json!({
                    "jobId": jid, "ok": true,
                    "report": {"out": out, "files": report.files_added, "archiveBytes": report.bytes_out}
                }));
            }
            Err(e) => {
                let _ = app2.emit("job-done", serde_json::json!({"jobId": jid, "ok": false, "error": e.to_string()}));
            }
        }
        if let Some(st) = app2.try_state::<AppState>() {
            st.jobs.finish(&jid);
        }
    });
    Ok(job_id)
}

#[tauri::command]
pub fn game_pack_restore(
    app: AppHandle,
    state: State<AppState>,
    pack: String,
    game_dir: String,
    save_root: String,
) -> Result<String, String> {
    let (job_id, ctl) = state.jobs.new_job();
    let app2 = app.clone();
    let jid = job_id.clone();
    std::thread::spawn(move || {
        let ctl2 = ctl.clone();
        let mut progress_cb = |p: engine::Progress| {
            jobs::emit_progress(&app2, &jid, &p);
            if ctl2.cancelled.load(Ordering::Relaxed) {
                engine::Control::Cancel
            } else {
                engine::Control::Continue
            }
        };
        let mut conflict_cb = |existing: &Path| {
            match jobs::ask_conflict(&app2, &jid, &ctl, existing, 0, 0) {
                ConflictDecision::Replace | ConflictDecision::ReplaceAll => {
                    engine::ConflictDecision::Replace
                }
                ConflictDecision::Rename | ConflictDecision::RenameAll => {
                    engine::ConflictDecision::Rename
                }
                _ => engine::ConflictDecision::Skip,
            }
        };
        let result = engine::game_pack_restore(
            Path::new(&pack),
            Path::new(&game_dir),
            Path::new(&save_root),
            None,
            &mut conflict_cb,
            &mut progress_cb,
        );
        jobs::clear_taskbar(&app2);
        match result {
            Ok(report) => {
                let _ = app2.emit("job-done", serde_json::json!({
                    "jobId": jid, "ok": true,
                    "report": {"filesRestored": report.files_restored, "verified": report.verified, "skipped": report.skipped}
                }));
            }
            Err(e) => {
                let _ = app2.emit("job-done", serde_json::json!({"jobId": jid, "ok": false, "error": e.to_string()}));
            }
        }
        if let Some(st) = app2.try_state::<AppState>() {
            st.jobs.finish(&jid);
        }
    });
    Ok(job_id)
}

#[tauri::command]
pub fn export_file_list(path: String, format: String) -> Result<String, String> {
    let info = engine::list_archive(Path::new(&path), None).map_err(|e| e.to_string())?;
    let fmt = if format == "csv" {
        engine::ListFormat::Csv
    } else {
        engine::ListFormat::Text
    };
    Ok(engine::export_file_list(&info, fmt))
}

#[tauri::command]
pub fn save_text_file(path: String, content: String) -> Result<bool, String> {
    std::fs::write(&path, content).map(|_| true).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_settings(state: State<AppState>) -> Settings {
    state.persist.lock().unwrap().settings.clone()
}

#[tauri::command]
pub fn save_settings(app: AppHandle, state: State<AppState>, settings: Settings) -> Result<bool, String> {
    {
        let mut p = state.persist.lock().unwrap();
        p.settings = settings.clone();
    }
    state.save();
    crate::platform::apply_integration(&settings);
    crate::watch::refresh(&app, &state);
    Ok(true)
}

#[tauri::command]
pub fn get_recents(state: State<AppState>) -> Vec<Recent> {
    state.persist.lock().unwrap().recents.clone()
}

#[tauri::command]
pub fn get_favorites(state: State<AppState>) -> Vec<String> {
    state.persist.lock().unwrap().favorites.clone()
}

#[tauri::command]
pub fn toggle_favorite(state: State<AppState>, path: String) -> Vec<String> {
    let mut p = state.persist.lock().unwrap();
    if let Some(i) = p.favorites.iter().position(|f| f == &path) {
        p.favorites.remove(i);
    } else {
        p.favorites.push(path);
    }
    let out = p.favorites.clone();
    drop(p);
    state.save();
    out
}

#[tauri::command]
pub fn stats(state: State<AppState>) -> serde_json::Value {
    let p = state.persist.lock().unwrap();
    serde_json::json!({
        "spaceSavedBytes": p.stats.space_saved_bytes,
        "archivesCreated": p.stats.archives_created,
        "filesExtracted": p.stats.files_extracted,
        "bytesExtracted": p.stats.bytes_extracted,
    })
}

#[tauri::command]
pub fn prepare_drag_out(path: String, entry: String, password: Option<String>) -> Result<String, String> {
    engine::extract_entry_to_temp(Path::new(&path), &entry, password.as_deref())
        .map(|p| p.to_string_lossy().to_string())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn open_nested(path: String, entry: String, password: Option<String>) -> Result<serde_json::Value, String> {
    let tmp = engine::extract_entry_to_temp(Path::new(&path), &entry, password.as_deref())
        .map_err(|e| e.to_string())?;
    let info = engine::list_archive(&tmp, None).map_err(|e| e.to_string())?;
    Ok(serde_json::json!({
        "tempPath": tmp.to_string_lossy(),
        "info": to_dto(info, &tmp.to_string_lossy()),
    }))
}

#[tauri::command]
pub fn mount_folder(path: String, password: Option<String>) -> Result<String, String> {
    // Best-effort mount (feature 47): extract to a temp folder and
    // open it in the file manager. True WinFsp/FUSE mounting is
    // reported as staged in the release notes.
    let stem = Path::new(&path)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "archive".into());
    let dest = std::env::temp_dir().join("ZipRAR-mount").join(stem);
    let _ = std::fs::create_dir_all(&dest);
    let opts = engine::ExtractOptions {
        dest: dest.clone(),
        selection: None,
        password,
        conflict: engine::ConflictPolicy::Replace,
        smart_extract: false,
        low_space: false,
        keep_zip: true,
        delete_source_after: false,
        rescue: false,
        threads: 0,
        paused: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        cancelled: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        resume_from: None,
        job_state_path: None,
    };
    let mut pcb = |_p: engine::Progress| engine::Control::Continue;
    let mut ccb = |_e: &Path| engine::ConflictDecision::Replace;
    engine::extract(Path::new(&path), &opts, &mut pcb, &mut ccb).map_err(|e| e.to_string())?;
    Ok(dest.to_string_lossy().to_string())
}

#[tauri::command]
pub fn reveal_path(app: AppHandle, path: String) -> Result<bool, String> {
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .open_path(path, None::<&str>)
        .map(|_| true)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn defender_scan(path: String) -> serde_json::Value {
    crate::platform::scan_path(&path)
}

#[tauri::command]
pub fn report_problem_send(
    app: AppHandle,
    state: State<AppState>,
    report_type: String,
    description: String,
    steps: String,
    email: String,
) -> Result<serde_json::Value, String> {
    let draft = serde_json::json!({
        "type": report_type, "description": description, "steps": steps, "email": email,
        "version": env!("CARGO_PKG_VERSION"),
    });
    {
        let mut p = state.persist.lock().unwrap();
        p.report_draft = Some(draft.clone());
    }
    state.save();
    let subject = format!("[ZipRAR by CJVFX] {} report", report_type);
    let body = format!(
        "What happened:\n{}\n\nSteps to reproduce:\n{}\n\nApp version: {}\nReply email: {}",
        description,
        steps,
        env!("CARGO_PKG_VERSION"),
        email
    );
    let mailto = format!(
        "mailto:carljustinedagohoy@gmail.com?subject={}&body={}",
        urlencode(&subject),
        urlencode(&body)
    );
    use tauri_plugin_opener::OpenerExt;
    let _ = app.opener().open_url(mailto.clone(), None::<&str>);
    Ok(serde_json::json!({"mailto": mailto, "savedDraft": true}))
}

fn urlencode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

#[tauri::command]
pub fn resume_pending_job(state: State<AppState>) -> Option<serde_json::Value> {
    jobs::load_pending(&state.data_dir).map(|j| {
        serde_json::json!({
            "kind": j.kind, "archive": j.archive, "dest": j.dest, "started": j.started
        })
    })
}

#[tauri::command]
pub fn dismiss_pending_job(state: State<AppState>) {
    jobs::clear_pending(&state.data_dir);
}

#[tauri::command]
pub fn create_sfx(
    app: AppHandle,
    sources: Vec<String>,
    out: String,
    level: u8,
    password: Option<String>,
) -> Result<serde_json::Value, String> {
    // Self-extracting archive (feature 32): stub exe + appended ZIP.
    let stub_candidates = [
        app.path()
            .resource_dir()
            .map(|d| d.join("stub").join(if cfg!(windows) { "sfx-stub.exe" } else { "sfx-stub" }))
            .unwrap_or_default(),
        std::env::current_exe()
            .map(|e| e.parent().map(|d| d.join("stub").join("sfx-stub.exe")).unwrap_or_default())
            .unwrap_or_default(),
    ];
    let stub = stub_candidates
        .iter()
        .find(|p| p.exists())
        .ok_or("The SFX stub is missing from this build.")?
        .clone();
    let tmp_zip = std::env::temp_dir().join("archiver-sfx-payload.zip");
    let opts = engine::CreateOptions {
        format: engine::CreateFormat::Zip,
        level,
        password,
        split_size: None,
        comment: Some("Self-extracting archive by ZipRAR by CJVFX".into()),
        verify_after: true,
        manifest_sidecar: false,
        rar_tool: None,
        solid: false,
        recovery_record: false,
        encrypt_headers: true,
        threads: 0,
        paused: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        cancelled: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
    };
    let srcs: Vec<PathBuf> = sources.iter().map(PathBuf::from).collect();
    let mut pcb = |_p: engine::Progress| engine::Control::Continue;
    engine::create_archive(&srcs, &tmp_zip, &opts, &mut pcb).map_err(|e| e.to_string())?;
    let stub_bytes = std::fs::read(&stub).map_err(|e| e.to_string())?;
    let zip_bytes = std::fs::read(&tmp_zip).map_err(|e| e.to_string())?;
    let mut out_file = std::fs::File::create(&out).map_err(|e| e.to_string())?;
    use std::io::Write;
    out_file.write_all(&stub_bytes).map_err(|e| e.to_string())?;
    out_file.write_all(&zip_bytes).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&tmp_zip);
    Ok(serde_json::json!({"out": out, "bytes": stub_bytes.len() + zip_bytes.len()}))
}

#[tauri::command]
pub fn dupe_delete(paths: Vec<String>) -> Result<serde_json::Value, String> {
    // Only ever called from the Dupe results dialog after the user
    // explicitly confirms the exact files listed. The engine scan
    // itself is report-only.
    let mut deleted = 0usize;
    let mut failed: Vec<String> = vec![];
    for p in &paths {
        match std::fs::remove_file(p) {
            Ok(()) => deleted += 1,
            Err(e) => failed.push(format!("{}: {}", p, e)),
        }
    }
    Ok(serde_json::json!({"deleted": deleted, "failed": failed}))
}

/// The Explorer verb the app was launched with, if any. The
/// frontend calls this once after init so a slow webview load
/// cannot miss the cli-extract / cli-test event.
#[tauri::command]
pub fn take_pending_cli(state: tauri::State<'_, AppState>) -> Option<serde_json::Value> {
    state.pending_cli.lock().unwrap().take()
}

#[tauri::command]
pub fn app_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}
