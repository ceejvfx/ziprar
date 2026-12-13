use crate::state::AppState;
use archiver_engine as engine;
use notify::{Event, EventKind, RecursiveMode, Watcher as _};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

pub struct Watcher {
    _inner: notify::RecommendedWatcher,
}

pub fn refresh(app: &AppHandle, state: &AppState) {
    let settings = state.persist.lock().unwrap().settings.clone();
    let mut slot = state.watcher.lock().unwrap();
    *slot = None;
    if !settings.watch_folder_enabled || settings.watch_folder.is_empty() {
        return;
    }
    let folder = PathBuf::from(&settings.watch_folder);
    if !folder.is_dir() {
        return;
    }
    let app2 = app.clone();
    let auto = settings.watch_auto_extract;
    let seen: Arc<Mutex<HashMap<PathBuf, Instant>>> = Arc::new(Mutex::new(HashMap::new()));
    let watcher = notify::recommended_watcher(move |res: Result<Event, notify::Error>| {
        if let Ok(event) = res {
            if matches!(event.kind, EventKind::Create(_) | EventKind::Modify(_)) {
                for path in event.paths {
                    if engine::detect_format(&path) == engine::ArchiveFormat::Unknown {
                        continue;
                    }
                    // Debounce: ignore repeat events within 3 seconds.
                    {
                        let mut s = seen.lock().unwrap();
                        let now = Instant::now();
                        if let Some(t) = s.get(&path) {
                            if now.duration_since(*t) < Duration::from_secs(3) {
                                continue;
                            }
                        }
                        s.insert(path.clone(), now);
                    }
                    let _ = app2.emit(
                        "watch-archive",
                        serde_json::json!({"path": path.to_string_lossy(), "autoExtract": auto}),
                    );
                    if auto {
                        // Wait for the file to finish copying (size stable).
                        let p2 = path.clone();
                        let app3 = app2.clone();
                        std::thread::spawn(move || {
                            let mut last = 0u64;
                            for _ in 0..20 {
                                std::thread::sleep(Duration::from_millis(500));
                                let cur = std::fs::metadata(&p2).map(|m| m.len()).unwrap_or(0);
                                if cur == last && cur > 0 {
                                    break;
                                }
                                last = cur;
                            }
                            let dest = p2
                                .parent()
                                .map(|d| d.join(p2.file_stem().unwrap_or_default()))
                                .unwrap_or_default();
                            let opts = engine::ExtractOptions {
                                dest: dest.clone(),
                                selection: None,
                                password: None,
                                conflict: engine::ConflictPolicy::Skip,
                                smart_extract: true,
                                low_space: false,
                                keep_zip: true,
                                delete_source_after: false,
                                rescue: false,
                                threads: 0,
                                paused: Arc::new(std::sync::atomic::AtomicBool::new(false)),
                                cancelled: Arc::new(std::sync::atomic::AtomicBool::new(false)),
                                resume_from: None,
                                job_state_path: None,
                            };
                            let mut pcb = |_p: engine::Progress| engine::Control::Continue;
                            let mut ccb = |_e: &std::path::Path| engine::ConflictDecision::Skip;
                            let ok = engine::extract(&p2, &opts, &mut pcb, &mut ccb).is_ok();
                            let _ = app3.emit(
                                "watch-extracted",
                                serde_json::json!({"path": p2.to_string_lossy(), "dest": dest.to_string_lossy(), "ok": ok}),
                            );
                        });
                    }
                }
            }
        }
    });
    if let Ok(mut w) = watcher {
        if w.watch(&folder, RecursiveMode::NonRecursive).is_ok() {
            *slot = Some(Watcher { _inner: w });
        }
    }
}

pub fn start(app: &AppHandle) {
    if let Some(state) = app.try_state::<AppState>() {
        refresh(app, &state);
    }
}
