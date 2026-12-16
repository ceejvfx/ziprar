use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub theme: String, // "system" | "light" | "dark"
    #[serde(rename = "extractDest", alias = "default_extract_folder")]
    pub default_extract_folder: String,
    #[serde(rename = "level", alias = "compression_level")]
    pub compression_level: u8,
    #[serde(alias = "smart_extract")]
    pub smart_extract: bool,
    #[serde(rename = "lowSpace", alias = "low_space_default")]
    pub low_space_default: bool,
    #[serde(alias = "keep_zip")]
    pub keep_zip: bool,
    #[serde(alias = "delete_source_after")]
    pub delete_source_after: bool,
    #[serde(alias = "context_menu")]
    pub context_menu: bool,
    #[serde(alias = "file_associations")]
    pub file_associations: bool,
    #[serde(alias = "watch_folder_enabled")]
    pub watch_folder_enabled: bool,
    #[serde(alias = "watch_folder")]
    pub watch_folder: String,
    #[serde(alias = "watch_auto_extract")]
    pub watch_auto_extract: bool,
    #[serde(rename = "autoCheckUpdates", alias = "update_auto_check")]
    pub update_auto_check: bool,
    #[serde(rename = "betaChannel", alias = "update_beta")]
    pub update_beta: bool,
    #[serde(alias = "cpu_limit")]
    pub cpu_limit: String, // "low" | "normal" | "high"
    /// Path to the user's RARLAB Rar tool for RAR creation.
    /// Empty = auto-detect.
    #[serde(alias = "rar_tool_path")]
    pub rar_tool_path: String,
    #[serde(alias = "first_run_done")]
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
            context_menu: true,
            file_associations: true,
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
#[serde(rename_all = "camelCase")]
pub struct Recent {
    pub path: String,
    pub name: String,
    pub last_opened: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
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
    /// Explorer verb from the command line ("extract-here --gui" etc.)
    /// waiting for the frontend to pick it up after init. The event
    /// emits alone can race a slow webview load, so the frontend
    /// pulls this once it is ready.
    pub pending_cli: Mutex<Option<serde_json::Value>>,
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
            pending_cli: Mutex::new(None),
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
