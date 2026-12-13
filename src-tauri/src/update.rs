use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

const REPO: &str = "ceejvfx/ziprar";

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub available: bool,
    pub version: String,
    pub notes: String,
    pub download_url: String,
    pub asset_name: String,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct DownloadCount {
    pub total: u64,
    pub windows: u64,
    pub linux: u64,
}

/// Sum GitHub's per-asset download_count across all releases.
/// Offline-safe: returns Err so the UI can simply hide the row.
#[tauri::command]
pub async fn download_count() -> Result<DownloadCount, String> {
    let client = reqwest::Client::builder()
        .user_agent("ZipRAR")
        .timeout(std::time::Duration::from_secs(8))
        .build()
        .map_err(|e| e.to_string())?;
    let url = format!(
        "https://api.github.com/repos/{}/releases?per_page=100",
        REPO
    );
    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|_| "offline".to_string())?;
    if !resp.status().is_success() {
        return Err("offline".to_string());
    }
    let json: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    let mut out = DownloadCount {
        total: 0,
        windows: 0,
        linux: 0,
    };
    if let Some(releases) = json.as_array() {
        for rel in releases {
            if let Some(assets) = rel["assets"].as_array() {
                for a in assets {
                    let c = a["download_count"].as_u64().unwrap_or(0);
                    let name = a["name"].as_str().unwrap_or("").to_lowercase();
                    out.total += c;
                    if name.ends_with(".exe") || name.contains("portable") {
                        out.windows += c;
                    } else if name.ends_with(".appimage") || name.ends_with(".deb") {
                        out.linux += c;
                    }
                }
            }
        }
    }
    Ok(out)
}

fn version_gt(a: &str, b: &str) -> bool {
    let parse = |s: &str| -> Vec<u64> {
        s.trim_start_matches('v')
            .split(|c| c == '.' || c == '-')
            .filter_map(|p| p.parse::<u64>().ok())
            .collect()
    };
    let (va, vb) = (parse(a), parse(b));
    for i in 0..va.len().max(vb.len()) {
        let (x, y) = (va.get(i).copied().unwrap_or(0), vb.get(i).copied().unwrap_or(0));
        if x != y {
            return x > y;
        }
    }
    false
}

fn pick_asset(assets: &[serde_json::Value]) -> Option<(String, String)> {
    let wanted: &[&str] = if cfg!(windows) {
        &["_x64-setup.exe", ".exe"]
    } else if cfg!(target_os = "linux") {
        &[".AppImage", ".deb"]
    } else {
        &[".dmg"]
    };
    for w in wanted {
        for a in assets {
            let name = a["name"].as_str().unwrap_or("");
            if name.ends_with(w) {
                return Some((
                    a["browser_download_url"].as_str().unwrap_or("").to_string(),
                    name.to_string(),
                ));
            }
        }
    }
    None
}

#[tauri::command]
pub async fn check_update(beta: bool) -> Result<UpdateInfo, String> {
    let client = reqwest::Client::builder()
        .user_agent("ZipRAR")
        .build()
        .map_err(|e| e.to_string())?;
    let url = if beta {
        format!("https://api.github.com/repos/{}/releases?per_page=10", REPO)
    } else {
        format!("https://api.github.com/repos/{}/releases/latest", REPO)
    };
    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|_| "Could not reach GitHub. Check your connection and try again.".to_string())?;
    if !resp.status().is_success() {
        return Ok(UpdateInfo {
            available: false,
            version: env!("CARGO_PKG_VERSION").to_string(),
            notes: String::new(),
            download_url: String::new(),
            asset_name: String::new(),
        });
    }
    let json: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    let release = if beta {
        json.as_array()
            .and_then(|a| a.first().cloned())
            .unwrap_or(serde_json::Value::Null)
    } else {
        json
    };
    let tag = release["tag_name"].as_str().unwrap_or("").to_string();
    let current = env!("CARGO_PKG_VERSION");
    let available = !tag.is_empty() && version_gt(&tag, current);
    let (dl, name) = release["assets"]
        .as_array()
        .and_then(|a| pick_asset(a))
        .unwrap_or_default();
    Ok(UpdateInfo {
        available,
        version: tag.trim_start_matches('v').to_string(),
        notes: release["body"].as_str().unwrap_or("").to_string(),
        download_url: dl,
        asset_name: name,
    })
}

#[tauri::command]
pub fn install_update(app: AppHandle, state: tauri::State<crate::state::AppState>, download_url: String, asset_name: String) -> Result<String, String> {
    let (job_id, ctl) = state.jobs.new_job();
    let jid = job_id.clone();
    tauri::async_runtime::spawn(async move {
        let result = download_and_launch(&app, &jid, &download_url, &asset_name, &ctl).await;
        crate::jobs::clear_taskbar(&app);
        match result {
            Ok(()) => {
                let _ = app.emit("job-done", serde_json::json!({"jobId": jid, "ok": true, "report": {"updateLaunched": true}}));
            }
            Err(e) => {
                let _ = app.emit("job-done", serde_json::json!({"jobId": jid, "ok": false, "error": e}));
            }
        }
        if let Some(st) = app.try_state::<crate::state::AppState>() {
            st.jobs.finish(&jid);
        }
    });
    Ok(job_id)
}

async fn download_and_launch(
    app: &AppHandle,
    job_id: &str,
    url: &str,
    asset_name: &str,
    ctl: &crate::jobs::JobControl,
) -> Result<(), String> {
    use futures_util::StreamExt;
    use std::io::Write;
    use std::sync::atomic::Ordering;
    let client = reqwest::Client::builder()
        .user_agent("ZipRAR")
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client.get(url).send().await.map_err(|e| e.to_string())?;
    let total = resp.content_length().unwrap_or(0);
    let dest = std::env::temp_dir().join(if asset_name.is_empty() { "ZipRAR-update" } else { asset_name });
    let mut file = std::fs::File::create(&dest).map_err(|e| e.to_string())?;
    let mut stream = resp.bytes_stream();
    let mut done: u64 = 0;
    let started = std::time::Instant::now();
    while let Some(chunk) = stream.next().await {
        if ctl.cancelled.load(Ordering::Relaxed) {
            return Err("Update download cancelled.".into());
        }
        while ctl.paused.load(Ordering::Relaxed) && !ctl.cancelled.load(Ordering::Relaxed) {
            tokio_sleep().await;
        }
        let chunk = chunk.map_err(|e| e.to_string())?;
        file.write_all(&chunk).map_err(|e| e.to_string())?;
        done += chunk.len() as u64;
        let secs = started.elapsed().as_secs_f64().max(0.001);
        crate::jobs::emit_progress(
            app,
            job_id,
            &archiver_engine::Progress {
                done_bytes: done,
                total_bytes: total,
                current_file: asset_name.to_string(),
                files_done: 0,
                files_total: 1,
                bytes_per_sec: done as f64 / secs,
            },
        );
    }
    drop(file);
    // Launch the installer / AppImage.
    #[cfg(windows)]
    {
        std::process::Command::new(&dest)
            .spawn()
            .map_err(|e| format!("Downloaded the update but could not start it: {}", e))?;
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o755));
        std::process::Command::new(&dest)
            .spawn()
            .map_err(|e| format!("Downloaded the update but could not start it: {}", e))?;
    }
    Ok(())
}

async fn tokio_sleep() {
    std::thread::sleep(std::time::Duration::from_millis(150));
}
