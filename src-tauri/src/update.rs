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

/// Which release asset fits this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AssetKind {
    WindowsStandard,
    WindowsLegacyX64,
    WindowsLegacyX86,
    Linux,
    Other,
}

/// Windows build number from the registry (7601 = Win7 SP1,
/// 9200 = Win8, 9600 = Win8.1, 10240+ = Win10/11).
#[cfg(windows)]
fn windows_build() -> Option<u32> {
    let hklm = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE);
    let key = hklm
        .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
        .ok()?;
    let build: String = key.get_value("CurrentBuildNumber").ok()?;
    build.trim().parse::<u32>().ok()
}

#[cfg(not(windows))]
fn windows_build() -> Option<u32> {
    None
}

/// True when the OS itself is 64-bit (a 32-bit process on 64-bit
/// Windows sees PROCESSOR_ARCHITEW6432=AMD64).
fn os_is_x64() -> bool {
    if std::env::var("PROCESSOR_ARCHITEW6432")
        .map(|v| v.eq_ignore_ascii_case("AMD64"))
        .unwrap_or(false)
    {
        return true;
    }
    if std::env::var("PROCESSOR_ARCHITECTURE")
        .map(|v| v.eq_ignore_ascii_case("AMD64"))
        .unwrap_or(false)
    {
        return true;
    }
    cfg!(target_arch = "x86_64")
}

fn asset_kind() -> AssetKind {
    if cfg!(windows) {
        let legacy_os = windows_build().map(|b| b < 10240).unwrap_or(false);
        if legacy_os || !os_is_x64() {
            if os_is_x64() {
                AssetKind::WindowsLegacyX64
            } else {
                AssetKind::WindowsLegacyX86
            }
        } else {
            AssetKind::WindowsStandard
        }
    } else if cfg!(target_os = "linux") {
        AssetKind::Linux
    } else {
        AssetKind::Other
    }
}

/// Pick the release asset name for `kind` from asset names.
/// Windows 7/8 (and 32-bit Windows) get the Legacy installer;
/// Windows 10/11 64-bit gets the standard installer.
fn pick_asset_name(names: &[&str], kind: AssetKind) -> Option<String> {
    let find = |pred: &dyn Fn(&str) -> bool| -> Option<String> {
        names.iter().find(|n| pred(n)).map(|n| n.to_string())
    };
    match kind {
        AssetKind::WindowsStandard => find(&|n: &str| {
            n.ends_with("_x64-setup.exe") && !n.contains("Legacy")
        })
        .or_else(|| find(&|n: &str| n.ends_with(".exe") && !n.contains("Legacy"))),
        AssetKind::WindowsLegacyX64 => find(&|n: &str| n.ends_with("Legacy-x64-setup.exe"))
            .or_else(|| find(&|n: &str| n.contains("Legacy") && n.ends_with("-setup.exe"))),
        AssetKind::WindowsLegacyX86 => find(&|n: &str| n.ends_with("Legacy-x86-setup.exe"))
            .or_else(|| find(&|n: &str| n.contains("Legacy") && n.ends_with("-setup.exe"))),
        AssetKind::Linux => find(&|n: &str| n.ends_with(".AppImage"))
            .or_else(|| find(&|n: &str| n.ends_with(".deb"))),
        AssetKind::Other => find(&|n: &str| n.ends_with(".dmg")),
    }
}

fn pick_asset(assets: &[serde_json::Value]) -> Option<(String, String)> {
    let names: Vec<&str> = assets
        .iter()
        .map(|a| a["name"].as_str().unwrap_or(""))
        .collect();
    let picked = pick_asset_name(&names, asset_kind())?;
    assets.iter().find_map(|a| {
        if a["name"].as_str() == Some(picked.as_str()) {
            Some((
                a["browser_download_url"].as_str().unwrap_or("").to_string(),
                picked.clone(),
            ))
        } else {
            None
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: &[&str] = &[
        "ZipRAR.by.CJVFX_0.2.1_x64-setup.exe",
        "ZipRAR.by.CJVFX_0.2.1_Legacy-x64-setup.exe",
        "ZipRAR.by.CJVFX_0.2.1_Legacy-x86-setup.exe",
        "ZipRAR-portable.zip",
        "ZipRAR-Legacy-x64-portable.zip",
        "ZipRAR-Legacy-x86-portable.zip",
        "ZipRAR.by.CJVFX_0.2.1_amd64.AppImage",
        "ZipRAR.by.CJVFX_0.2.1_amd64.deb",
    ];

    #[test]
    fn standard_windows_gets_standard_setup() {
        assert_eq!(
            pick_asset_name(NAMES, AssetKind::WindowsStandard).as_deref(),
            Some("ZipRAR.by.CJVFX_0.2.1_x64-setup.exe")
        );
    }

    #[test]
    fn legacy_x64_gets_legacy_x64() {
        assert_eq!(
            pick_asset_name(NAMES, AssetKind::WindowsLegacyX64).as_deref(),
            Some("ZipRAR.by.CJVFX_0.2.1_Legacy-x64-setup.exe")
        );
    }

    #[test]
    fn legacy_x86_gets_legacy_x86() {
        assert_eq!(
            pick_asset_name(NAMES, AssetKind::WindowsLegacyX86).as_deref(),
            Some("ZipRAR.by.CJVFX_0.2.1_Legacy-x86-setup.exe")
        );
    }

    #[test]
    fn version_compare() {
        assert!(version_gt("v0.2.3", "0.2.2"));
        assert!(!version_gt("v0.2.2", "0.2.2"));
        assert!(!version_gt("v0.2.1", "0.2.2"));
        assert!(version_gt("v0.3.0", "0.2.9"));
        assert!(!version_gt("", "0.2.2"));
    }

    #[test]
    fn linux_gets_appimage() {
        assert_eq!(
            pick_asset_name(NAMES, AssetKind::Linux).as_deref(),
            Some("ZipRAR.by.CJVFX_0.2.1_amd64.AppImage")
        );
    }
}

#[tauri::command]
pub async fn check_update(beta: bool) -> Result<UpdateInfo, String> {
    let client = reqwest::Client::builder()
        .user_agent("ZipRAR")
        .timeout(std::time::Duration::from_secs(8))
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

/* ---------------- RARLAB Rar installer download ----------------
   Rar is RARLAB's product (free 40-day trial, then a licence is
   required by RARLAB). ZipRAR never bundles or hosts it: on the
   user's request it downloads the official installer from
   rarlab.com and launches it. ZipRAR itself stays free. */

/// Pinned official installers (verified on rarlab.com, Dec 2026).
/// Windows 7/8 use 7.01, the last line with a 32-bit build and
/// Windows 7 support; Windows 10/11 use the newest x64 build,
/// resolved from rarlab.com at download time.
const RAR_X64_PINNED: &str = "https://www.rarlab.com/rar/winrar-x64-723.exe";
const RAR_X64_WIN7: &str = "https://www.rarlab.com/rar/winrar-x64-701.exe";
const RAR_X32_WIN7: &str = "https://www.rarlab.com/rar/winrar-x32-701.exe";

/// Which official Rar installer fits this machine.
/// Returns (url, file name). Windows only.
async fn rar_installer_target() -> Result<(String, String), String> {
    if !cfg!(windows) {
        return Err(
            "Automatic Rar install is available on Windows. On Linux, install Rar from rarlab.com, then ZipRAR will detect it."
                .to_string(),
        );
    }
    if !os_is_x64() {
        return Ok((RAR_X32_WIN7.to_string(), "winrar-x32-701.exe".to_string()));
    }
    let legacy_os = windows_build().map(|b| b < 10240).unwrap_or(false);
    if legacy_os {
        return Ok((RAR_X64_WIN7.to_string(), "winrar-x64-701.exe".to_string()));
    }
    // Windows 10/11: resolve the newest x64 installer from
    // rarlab.com, falling back to the pinned build offline.
    let client = reqwest::Client::builder()
        .user_agent("ZipRAR")
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;
    if let Ok(resp) = client.get("https://www.rarlab.com/download.htm").send().await {
        if resp.status().is_success() {
            if let Ok(html) = resp.text().await {
                if let Some(name) = archiver_engine::latest_rar_x64_installer_name(&html) {
                    return Ok((format!("https://www.rarlab.com/rar/{}", name), name));
                }
            }
        }
    }
    Ok((RAR_X64_PINNED.to_string(), "winrar-x64-723.exe".to_string()))
}

/// Download the official RARLAB Rar installer from rarlab.com and
/// launch it (visible, so the user controls RARLAB's own options).
/// Runs as a job with download progress; the job report says
/// whether Rar is detected afterwards. Uninstalling ZipRAR never
/// removes Rar — it is the user's own RARLAB install.
#[tauri::command]
pub fn install_rar(
    app: AppHandle,
    state: tauri::State<crate::state::AppState>,
) -> Result<String, String> {
    if !cfg!(windows) {
        return Err(
            "Automatic Rar install is available on Windows. On Linux, install Rar from rarlab.com, then ZipRAR will detect it."
                .to_string(),
        );
    }
    let (job_id, ctl) = state.jobs.new_job();
    let jid = job_id.clone();
    tauri::async_runtime::spawn(async move {
        let result = download_and_run_rar_installer(&app, &jid, &ctl).await;
        crate::jobs::clear_taskbar(&app);
        match result {
            Ok(installed) => {
                let _ = app.emit(
                    "job-done",
                    serde_json::json!({"jobId": jid, "ok": true, "report": {"ok": true, "rarInstalled": installed}}),
                );
            }
            Err(e) => {
                let _ = app.emit(
                    "job-done",
                    serde_json::json!({"jobId": jid, "ok": false, "report": {"ok": false}, "error": e}),
                );
            }
        }
        if let Some(st) = app.try_state::<crate::state::AppState>() {
            st.jobs.finish(&jid);
        }
    });
    Ok(job_id)
}

async fn download_and_run_rar_installer(
    app: &AppHandle,
    job_id: &str,
    ctl: &crate::jobs::JobControl,
) -> Result<bool, String> {
    use futures_util::StreamExt;
    use std::io::Write;
    use std::sync::atomic::Ordering;
    let (url, file_name) = rar_installer_target().await?;
    let client = reqwest::Client::builder()
        .user_agent("ZipRAR")
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client.get(&url).send().await.map_err(|_| {
        "Could not download Rar from rarlab.com. Check your connection and try again, or get Rar from rarlab.com in your browser.".to_string()
    })?;
    if !resp.status().is_success() {
        return Err(
            "rarlab.com did not return the Rar installer. Try again, or get Rar from rarlab.com in your browser."
                .to_string(),
        );
    }
    let total = resp.content_length().unwrap_or(0);
    let dest = std::env::temp_dir().join(&file_name);
    let mut file = std::fs::File::create(&dest).map_err(|e| e.to_string())?;
    let mut stream = resp.bytes_stream();
    let mut done: u64 = 0;
    let started = std::time::Instant::now();
    while let Some(chunk) = stream.next().await {
        if ctl.cancelled.load(Ordering::Relaxed) {
            return Err("Rar download cancelled.".into());
        }
        let chunk = chunk.map_err(|_| {
            "The Rar download was interrupted. Check your connection and try again.".to_string()
        })?;
        file.write_all(&chunk).map_err(|e| e.to_string())?;
        done += chunk.len() as u64;
        let secs = started.elapsed().as_secs_f64().max(0.001);
        crate::jobs::emit_progress(
            app,
            job_id,
            &archiver_engine::Progress {
                done_bytes: done,
                total_bytes: total,
                current_file: file_name.clone(),
                files_done: 0,
                files_total: 1,
                bytes_per_sec: done as f64 / secs,
            },
        );
    }
    drop(file);
    // Launch RARLAB's installer visibly and wait for it to finish.
    let status = std::process::Command::new(&dest).status().map_err(|e| {
        format!(
            "Downloaded the Rar installer but could not start it: {}. You can run {} from your temp folder.",
            e, file_name
        )
    })?;
    let _ = status;
    // Rar counts as installed when the engine detects it now.
    Ok(archiver_engine::rar_tool_info(None).is_some())
}
