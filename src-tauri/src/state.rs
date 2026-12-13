use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: String, // "system" | "light" | "dark"
    pub default_extract_folder: String,
    pub compression_level: u8,
    pub smart_extract: bool,
    pub low_space_default: bool,
    pub keep_zip: bool,
    pub delete_source_after: bool,
    pub context_menu: bool,
    pub file_associations: bool,
    pub watch_folder_enabled: bool,
    pub watch_folder: String,
    pub watch_auto_extract: bool,
    pub update_auto_check: bool,
    pub update_beta: bool,
    pub cpu_limit: String, // "low" | "normal" | "high"
    /// Path to the user's RARLAB Rar tool for RAR creation.
    /// Empty = auto-detect.
    pub rar_tool_path: String,
    pub first_run_done: bool,
    pub portable: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: "system".into(),
            default_extract_folder: String::new(),
            compression_level: 6,
            smart_extract: true,
            low_space_default: false,
            keep_zip: false,
            delete_source_after: false,
            context_menu: false,
            file_associations: false,
            watch_folder_enabled: false,
            watch_folder: String::new(),
            watch_auto_extract: false,
            update_auto_check: true,
            update_beta: false,
            cpu_limit: "normal".into(),
            rar_tool_path: String::new(),
            first_run_done: false,
            portable: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Recent {
    pub path: String,
    pub name: String,
    pub last_opened: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Stats {
    pub space_saved_bytes: u64,
    pub archives_created: u64,
    pub files_extracted: u64,
    pub bytes_extracted: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Persist {
    pub settings: Settings,
    pub recents: Vec<Recent>,
    pub favorites: Vec<String>,
    pub stats: Stats,
    pub report_draft: Option<serde_json::Value>,
}

pub struct AppState {
    pub persist: Mutex<Persist>,
    pub data_dir: PathBuf,
    pub jobs: crate::jobs::JobManager,
    pub lan: Mutex<Option<crate::lan::LanServer>>,
    pub watcher: Mutex<Option<crate::watch::Watcher>>,
}

pub fn data_dir() -> PathBuf {
    // Portable mode: a "portable.txt" beside the executable keeps
    // settings next to the exe (feature 38).
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if dir.join("portable.txt").exists() {
                let d = dir.join("ZipRAR-data");
                let _ = std::fs::create_dir_all(&d);
                return d;
            }
        }
    }
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    let d = base.join("ZipRAR");
    let _ = std::fs::create_dir_all(&d);
    d
}

impl AppState {
    pub fn new() -> Self {
        let dir = data_dir();
        let persist = load_persist(&dir);
        AppState {
            persist: Mutex::new(persist),
            data_dir: dir,
            jobs: crate::jobs::JobManager::new(),
            lan: Mutex::new(None),
            watcher: Mutex::new(None),
        }
    }

    pub fn save(&self) {
        let p = self.persist.lock().unwrap();
        save_persist(&self.data_dir, &p);
    }
}

fn load_persist(dir: &PathBuf) -> Persist {
    let file = dir.join("state.json");
    if let Ok(text) = std::fs::read_to_string(&file) {
        if let Ok(mut p) = serde_json::from_str::<Persist>(&text) {
            p.settings.portable = dir.join("portable.txt").exists()
                || std::env::current_exe()
                    .ok()
                    .and_then(|e| e.parent().map(|d| d.join("portable.txt").exists()))
                    .unwrap_or(false);
            return p;
        }
    }
    Persist::default()
}

fn save_persist(dir: &PathBuf, p: &Persist) {
    let file = dir.join("state.json");
    if let Ok(text) = serde_json::to_string_pretty(p) {
        let tmp = dir.join("state.json.tmp");
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, &file);
        }
    }
}

pub fn now_secs() -> i64 {
    chrono::Utc::now().timestamp()
}
