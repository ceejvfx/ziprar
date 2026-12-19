use archiver_engine as engine;
use serde::Serialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager};

#[derive(Clone)]
pub struct JobControl {
    pub paused: Arc<AtomicBool>,
    pub cancelled: Arc<AtomicBool>,
    pub conflict_tx: std::sync::mpsc::Sender<ConflictDecision>,
    pub conflict_rx: Arc<Mutex<std::sync::mpsc::Receiver<ConflictDecision>>>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ConflictDecision {
    Replace,
    Skip,
    Rename,
    ReplaceAll,
    SkipAll,
    RenameAll,
}

pub struct JobManager {
    jobs: Mutex<HashMap<String, JobControl>>,
    counter: Mutex<u64>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ProgressEvent {
    job_id: String,
    done_bytes: u64,
    total_bytes: u64,
    current_file: String,
    files_done: usize,
    files_total: usize,
    bytes_per_sec: f64,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ConflictEvent {
    job_id: String,
    file: String,
    existing_size: u64,
    existing_modified: i64,
    new_size: u64,
    new_modified: i64,
}

impl JobManager {
    pub fn new() -> Self {
        JobManager {
            jobs: Mutex::new(HashMap::new()),
            counter: Mutex::new(0),
        }
    }

    pub fn new_job(&self) -> (String, JobControl) {
        let mut c = self.counter.lock().unwrap();
        *c += 1;
        let id = format!("job-{}", *c);
        let (tx, rx) = std::sync::mpsc::channel();
        let ctl = JobControl {
            paused: Arc::new(AtomicBool::new(false)),
            cancelled: Arc::new(AtomicBool::new(false)),
            conflict_tx: tx,
            conflict_rx: Arc::new(Mutex::new(rx)),
        };
        self.jobs.lock().unwrap().insert(id.clone(), ctl.clone());
        (id, ctl)
    }

    pub fn control(&self, id: &str) -> Option<JobControl> {
        self.jobs.lock().unwrap().get(id).cloned()
    }

    pub fn finish(&self, id: &str) {
        self.jobs.lock().unwrap().remove(id);
    }

    /// Jobs currently registered (running or paused). The update
    /// installer must not start while an archive job is active.
    pub fn active_count(&self) -> usize {
        self.jobs.lock().unwrap().len()
    }
}

/// Progress arrives per decompression chunk; forwarding every chunk
/// floods the webview with IPC + repaints and makes extraction feel
/// laggy. Emit at most ~12 times a second (and always the final
/// update), which still looks perfectly smooth.
fn should_emit(job_id: &str, p: &engine::Progress) -> bool {
    use std::sync::Mutex as StdMutex;
    use std::time::{Duration, Instant};
    static LAST: StdMutex<Option<(String, Instant, usize)>> = StdMutex::new(None);
    let now = Instant::now();
    let mut last = LAST.lock().unwrap();
    let is_final = p.total_bytes > 0 && p.done_bytes >= p.total_bytes;
    match &*last {
        Some((id, t, files)) if id == job_id && !is_final => {
            if now.duration_since(*t) < Duration::from_millis(80) && p.files_done == *files {
                return false;
            }
        }
        _ => {}
    }
    *last = Some((job_id.to_string(), now, p.files_done));
    true
}

pub fn emit_progress(app: &AppHandle, job_id: &str, p: &engine::Progress) {
    if !should_emit(job_id, p) {
        return;
    }
    let _ = app.emit(
        "job-progress",
        ProgressEvent {
            job_id: job_id.to_string(),
            done_bytes: p.done_bytes,
            total_bytes: p.total_bytes,
            current_file: p.current_file.clone(),
            files_done: p.files_done,
            files_total: p.files_total,
            bytes_per_sec: p.bytes_per_sec,
        },
    );
    // Taskbar progress (feature 20). Best effort on every platform.
    if let Some(win) = app.get_webview_window("main") {
        let pct = if p.total_bytes > 0 {
            ((p.done_bytes as f64 / p.total_bytes as f64) * 100.0) as u64
        } else {
            0
        };
        let _ = win.set_progress_bar(tauri::window::ProgressBarState {
            status: Some(tauri::window::ProgressBarStatus::Normal),
            progress: Some(pct.min(100)),
        });
    }
}

pub fn clear_taskbar(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.set_progress_bar(tauri::window::ProgressBarState {
            status: Some(tauri::window::ProgressBarStatus::None),
            progress: None,
        });
    }
}

/// Ask the UI what to do about an existing file; blocks the job
/// thread until the user decides (or the job is cancelled).
pub fn ask_conflict(
    app: &AppHandle,
    job_id: &str,
    ctl: &JobControl,
    existing: &std::path::Path,
    new_size: u64,
    new_modified: i64,
) -> ConflictDecision {
    let (esize, emod) = std::fs::metadata(existing)
        .map(|m| {
            (
                m.len(),
                m.modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0),
            )
        })
        .unwrap_or((0, 0));
    let _ = app.emit(
        "job-conflict",
        ConflictEvent {
            job_id: job_id.to_string(),
            file: existing.to_string_lossy().to_string(),
            existing_size: esize,
            existing_modified: emod,
            new_size,
            new_modified,
        },
    );
    loop {
        if ctl.cancelled.load(Ordering::Relaxed) {
            return ConflictDecision::Skip;
        }
        let rx = ctl.conflict_rx.lock().unwrap();
        match rx.recv_timeout(std::time::Duration::from_millis(200)) {
            Ok(d) => return d,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(_) => return ConflictDecision::Skip,
        }
    }
}

// ---- Resume state (feature 54) -------------------------------------------

#[derive(serde::Serialize, serde::Deserialize, Clone)]
pub struct PendingJob {
    pub kind: String, // "extract" | "create"
    pub archive: String,
    pub dest: String,
    pub done_entries: Vec<String>,
    pub started: i64,
}

pub fn pending_job_path(data_dir: &PathBuf) -> PathBuf {
    data_dir.join("pending-job.json")
}

pub fn save_pending(data_dir: &PathBuf, job: &PendingJob) {
    if let Ok(text) = serde_json::to_string(job) {
        let _ = std::fs::write(pending_job_path(data_dir), text);
    }
}

pub fn load_pending(data_dir: &PathBuf) -> Option<PendingJob> {
    let text = std::fs::read_to_string(pending_job_path(data_dir)).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn clear_pending(data_dir: &PathBuf) {
    let _ = std::fs::remove_file(pending_job_path(data_dir));
}
