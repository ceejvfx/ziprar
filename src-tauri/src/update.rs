use serde::{Deserialize, Serialize};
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
    /// Release asset size in bytes (0 when the release omits it).
    pub asset_size: u64,
    /// Release asset integrity digest as GitHub reports it
    /// ("sha256:<hex>"), empty when the release provides none.
    pub asset_digest: String,
    /// A newer release exists but carries no asset for this machine.
    pub newer_without_asset: bool,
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
    WindowsPortable,
    WindowsLegacyPortableX64,
    WindowsLegacyPortableX86,
    Linux,
    Other,
}

/// True when this copy runs from the portable zip (the packaging
/// drops a portable.txt marker beside the exe). Portable copies
/// update from the portable zip, never from the installer.
fn is_portable_install() -> bool {
    if !cfg!(windows) {
        return false;
    }
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|d| d.join("portable.txt")))
        .map(|marker| marker.is_file())
        .unwrap_or(false)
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
        let portable = is_portable_install();
        if legacy_os || !os_is_x64() {
            if os_is_x64() {
                if portable {
                    AssetKind::WindowsLegacyPortableX64
                } else {
                    AssetKind::WindowsLegacyX64
                }
            } else if portable {
                AssetKind::WindowsLegacyPortableX86
            } else {
                AssetKind::WindowsLegacyX86
            }
        } else if portable {
            AssetKind::WindowsPortable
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
        AssetKind::WindowsPortable => find(&|n: &str| n == "ZipRAR-portable.zip")
            .or_else(|| find(&|n: &str| n.ends_with("-portable.zip") && !n.contains("Legacy"))),
        AssetKind::WindowsLegacyPortableX64 => {
            find(&|n: &str| n == "ZipRAR-Legacy-x64-portable.zip")
                .or_else(|| find(&|n: &str| n.contains("Legacy-x64") && n.ends_with("-portable.zip")))
        }
        AssetKind::WindowsLegacyPortableX86 => {
            find(&|n: &str| n == "ZipRAR-Legacy-x86-portable.zip")
                .or_else(|| find(&|n: &str| n.contains("Legacy-x86") && n.ends_with("-portable.zip")))
        }
        AssetKind::Linux => find(&|n: &str| n.ends_with(".AppImage"))
            .or_else(|| find(&|n: &str| n.ends_with(".deb"))),
        AssetKind::Other => find(&|n: &str| n.ends_with(".dmg")),
    }
}

/// The picked asset: (download URL, name, size, digest).
fn pick_asset(assets: &[serde_json::Value]) -> Option<(String, String, u64, String)> {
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
                a["size"].as_u64().unwrap_or(0),
                a["digest"].as_str().unwrap_or("").to_string(),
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
    fn portable_gets_portable_zip() {
        assert_eq!(
            pick_asset_name(NAMES, AssetKind::WindowsPortable).as_deref(),
            Some("ZipRAR-portable.zip")
        );
        assert_eq!(
            pick_asset_name(NAMES, AssetKind::WindowsLegacyPortableX64).as_deref(),
            Some("ZipRAR-Legacy-x64-portable.zip")
        );
        assert_eq!(
            pick_asset_name(NAMES, AssetKind::WindowsLegacyPortableX86).as_deref(),
            Some("ZipRAR-Legacy-x86-portable.zip")
        );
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
    if resp.status().as_u16() == 404 {
        // No release published yet: that is "no update", not an error.
        return Ok(UpdateInfo {
            available: false,
            version: env!("CARGO_PKG_VERSION").to_string(),
            notes: String::new(),
            download_url: String::new(),
            asset_name: String::new(),
            asset_size: 0,
            asset_digest: String::new(),
            newer_without_asset: false,
        });
    }
    if !resp.status().is_success() {
        return Err("Could not check for updates. Check your connection and try again.".to_string());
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
    let newer = !tag.is_empty() && version_gt(&tag, current);
    let (dl, name, size, digest) = release["assets"]
        .as_array()
        .and_then(|a| pick_asset(a))
        .unwrap_or_default();
    Ok(UpdateInfo {
        // Only prompt when this machine has a downloadable asset.
        available: newer && !dl.is_empty(),
        version: tag.trim_start_matches('v').to_string(),
        notes: release["body"].as_str().unwrap_or("").to_string(),
        download_url: dl.clone(),
        asset_name: name,
        asset_size: size,
        asset_digest: digest,
        newer_without_asset: newer && dl.is_empty(),
    })
}

/* ---------------- In-app update install ----------------
   The whole update happens inside ZipRAR: download with progress
   and cancel, verify size and SHA-256 against the release asset,
   then launch the installer (or apply the portable zip) from the
   app. No browser is ever opened. */

/// Keep only a plain file name from the release asset name, so a
/// crafted name can never escape the update folder.
fn sanitize_asset_name(name: &str) -> Result<String, String> {
    let base = name
        .rsplit(|c| c == '/' || c == '\\')
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    if base.is_empty() || base == "." || base == ".." || base.contains("..") {
        return Err("The update file name from the release looks wrong, so nothing was downloaded.".into());
    }
    let lower = base.to_lowercase();
    if !(lower.ends_with(".exe")
        || lower.ends_with(".zip")
        || lower.ends_with(".appimage")
        || lower.ends_with(".deb"))
    {
        return Err("The update file from the release is not an installer ZipRAR can run, so nothing was downloaded.".into());
    }
    Ok(base)
}

/// Only HTTPS downloads from GitHub's release hosts are accepted.
fn validate_download_url(url: &str) -> Result<(), String> {
    let parsed = reqwest::Url::parse(url)
        .map_err(|_| "The update download address looks wrong, so nothing was downloaded.".to_string())?;
    if parsed.scheme() != "https" {
        return Err("The update download address is not a secure (HTTPS) address, so nothing was downloaded.".into());
    }
    let host = parsed.host_str().unwrap_or("");
    if host == "github.com" || host.ends_with(".githubusercontent.com") {
        Ok(())
    } else {
        Err("The update download does not come from GitHub, so nothing was downloaded.".into())
    }
}

/// Normalize a GitHub asset digest ("sha256:<hex>" or bare hex)
/// to lowercase hex. None when no usable digest was provided.
fn parse_digest(digest: &str) -> Option<String> {
    let d = digest.trim().to_lowercase();
    let hex = d.strip_prefix("sha256:").unwrap_or(&d);
    if hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(hex.to_string())
    } else {
        None
    }
}

/// Verify a finished download against the release asset size and
/// SHA-256 digest (each checked only when the release provides it).
fn verify_download_file(
    path: &std::path::Path,
    expected_size: u64,
    expected_digest: &str,
) -> Result<(), String> {
    let actual_size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if expected_size > 0 && actual_size != expected_size {
        return Err(format!(
            "The downloaded update was incomplete ({} of {} bytes), so it was deleted and nothing was installed. Check your connection and try again.",
            actual_size, expected_size
        ));
    }
    if actual_size == 0 {
        return Err("The downloaded update was empty, so it was deleted and nothing was installed. Try again.".into());
    }
    if let Some(expected) = parse_digest(expected_digest) {
        let actual = archiver_engine::checksum_file(path, archiver_engine::ChecksumAlgo::Sha256)
            .map_err(|e| format!("Could not verify the downloaded update: {}", e))?;
        if actual.to_lowercase() != expected {
            return Err("The downloaded update did not pass its integrity check (SHA-256 mismatch), so it was deleted and nothing was installed. Try again.".into());
        }
    }
    Ok(())
}

fn update_dir() -> std::path::PathBuf {
    std::env::temp_dir().join("ziprar-update")
}


/// Arguments for `install_update`, accepting BOTH camelCase
/// (`downloadUrl`, what the current UI sends) and snake_case
/// (`download_url`, what older UI builds sent) for every field.
/// v0.2.4's updater failed with "missing required key
/// downloadUrl" because the two sides disagreed on spelling and
/// an undefined value dropped the key entirely; accepting both
/// spellings (and merging when both are present) makes that
/// class of failure impossible on every platform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallUpdateArgs {
    pub download_url: String,
    pub asset_name: String,
    pub expected_size: Option<u64>,
    pub expected_digest: Option<String>,
}

#[derive(Deserialize)]
struct InstallUpdateArgsRaw {
    #[serde(default)]
    download_url: Option<String>,
    #[serde(default, rename = "downloadUrl")]
    download_url_camel: Option<String>,
    #[serde(default)]
    asset_name: Option<String>,
    #[serde(default, rename = "assetName")]
    asset_name_camel: Option<String>,
    #[serde(default)]
    expected_size: Option<u64>,
    #[serde(default, rename = "expectedSize")]
    expected_size_camel: Option<u64>,
    #[serde(default)]
    expected_digest: Option<String>,
    #[serde(default, rename = "expectedDigest")]
    expected_digest_camel: Option<String>,
}

impl<'de> Deserialize<'de> for InstallUpdateArgs {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = InstallUpdateArgsRaw::deserialize(deserializer)?;
        let download_url = raw
            .download_url
            .filter(|v| !v.trim().is_empty())
            .or_else(|| raw.download_url_camel.filter(|v| !v.trim().is_empty()))
            .ok_or_else(|| {
                serde::de::Error::custom(
                    "missing update download address (downloadUrl/download_url)",
                )
            })?;
        let asset_name = raw
            .asset_name
            .filter(|v| !v.trim().is_empty())
            .or_else(|| raw.asset_name_camel.filter(|v| !v.trim().is_empty()))
            .ok_or_else(|| {
                serde::de::Error::custom("missing update file name (assetName/asset_name)")
            })?;
        Ok(InstallUpdateArgs {
            download_url,
            asset_name,
            expected_size: raw.expected_size.or(raw.expected_size_camel),
            expected_digest: raw.expected_digest.or(raw.expected_digest_camel),
        })
    }
}

#[tauri::command]
pub fn install_update(
    app: AppHandle,
    state: tauri::State<crate::state::AppState>,
    args: InstallUpdateArgs,
) -> Result<String, String> {
    let InstallUpdateArgs {
        download_url,
        asset_name,
        expected_size,
        expected_digest,
    } = args;
    // Validate before any job starts so bad input fails plainly.
    validate_download_url(&download_url)?;
    let safe_name = sanitize_asset_name(&asset_name)?;
    // Never start an update over a running archive job: the
    // installer replaces files the job may be using.
    if state.jobs.active_count() > 0 {
        return Err("BUSY: another ZipRAR job is still running. The update will start when it finishes.".into());
    }
    let (job_id, ctl) = state.jobs.new_job();
    let jid = job_id.clone();
    tauri::async_runtime::spawn(async move {
        let result = download_and_launch(
            &app,
            &jid,
            &download_url,
            &safe_name,
            expected_size.unwrap_or(0),
            expected_digest.as_deref().unwrap_or(""),
            &ctl,
        )
        .await;
        crate::jobs::clear_taskbar(&app);
        match result {
            Ok(mode) => {
                let _ = app.emit("job-done", serde_json::json!({"jobId": jid, "ok": true, "report": {"updateLaunched": true, "updateMode": mode}}));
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

/// Download the update inside the app, verify it, then launch it.
/// Returns the launch mode: "installer" | "portable" | "appimage" | "deb".
async fn download_and_launch(
    app: &AppHandle,
    job_id: &str,
    url: &str,
    asset_name: &str,
    expected_size: u64,
    expected_digest: &str,
    ctl: &crate::jobs::JobControl,
) -> Result<&'static str, String> {
    use futures_util::StreamExt;
    use std::io::Write;
    use std::sync::atomic::Ordering;
    let client = reqwest::Client::builder()
        .user_agent("ZipRAR")
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|_| "Could not download the update. Check your connection and try again.".to_string())?;
    if !resp.status().is_success() {
        return Err(format!(
            "The update server answered with an error (HTTP {}), so nothing was downloaded. Try again in a moment.",
            resp.status().as_u16()
        ));
    }
    let content_length = resp.content_length().unwrap_or(0);
    let total = if expected_size > 0 { expected_size } else { content_length };
    let dir = update_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dest = dir.join(asset_name);
    let partial = dir.join(format!("{}.part", asset_name));
    let cleanup = |p: &std::path::Path| {
        let _ = std::fs::remove_file(p);
    };
    let mut file = std::fs::File::create(&partial).map_err(|e| e.to_string())?;
    let mut stream = resp.bytes_stream();
    let mut done: u64 = 0;
    let started = std::time::Instant::now();
    let emit = |app: &AppHandle, done: u64, current: &str, bps: f64| {
        crate::jobs::emit_progress(
            app,
            job_id,
            &archiver_engine::Progress {
                done_bytes: done,
                total_bytes: total,
                current_file: current.to_string(),
                files_done: 0,
                files_total: 1,
                bytes_per_sec: bps,
            },
        );
    };
    emit(app, 0, asset_name, 0.0);
    while let Some(chunk) = stream.next().await {
        if ctl.cancelled.load(Ordering::Relaxed) {
            drop(file);
            cleanup(&partial);
            return Err("Update download cancelled.".into());
        }
        while ctl.paused.load(Ordering::Relaxed) && !ctl.cancelled.load(Ordering::Relaxed) {
            tokio_sleep().await;
        }
        if ctl.cancelled.load(Ordering::Relaxed) {
            drop(file);
            cleanup(&partial);
            return Err("Update download cancelled.".into());
        }
        let chunk = match chunk {
            Ok(c) => c,
            Err(_) => {
                drop(file);
                cleanup(&partial);
                return Err("The update download was interrupted, so the partial file was deleted and nothing was installed. Check your connection and try again.".into());
            }
        };
        if let Err(e) = file.write_all(&chunk) {
            drop(file);
            cleanup(&partial);
            return Err(format!("Could not save the update download: {}", e));
        }
        done += chunk.len() as u64;
        let secs = started.elapsed().as_secs_f64().max(0.001);
        emit(app, done, asset_name, done as f64 / secs);
    }
    if let Err(e) = file.flush() {
        drop(file);
        cleanup(&partial);
        return Err(format!("Could not save the update download: {}", e));
    }
    drop(file);
    if ctl.cancelled.load(Ordering::Relaxed) {
        cleanup(&partial);
        return Err("Update download cancelled.".into());
    }
    if content_length > 0 && done != content_length {
        cleanup(&partial);
        return Err(format!(
            "The downloaded update was incomplete ({} of {} bytes), so it was deleted and nothing was installed. Check your connection and try again.",
            done, content_length
        ));
    }
    emit(app, done, "Verifying download…", 0.0);
    if let Err(e) = verify_download_file(&partial, expected_size, expected_digest) {
        cleanup(&partial);
        return Err(e);
    }
    let _ = std::fs::remove_file(&dest);
    std::fs::rename(&partial, &dest).map_err(|e| format!("Could not finish the update download: {}", e))?;
    emit(app, done, "Starting the update…", 0.0);
    launch_update(app, &dest, asset_name)
}

/// Launch a verified update file from inside the app, then close
/// ZipRAR so the installer can replace its files (the .deb path
/// hands off to the system software center and stays open).
fn launch_update(app: &AppHandle, dest: &std::path::Path, asset_name: &str) -> Result<&'static str, String> {
    let lower = asset_name.to_lowercase();
    if lower.ends_with(".zip") {
        return apply_portable_update(app, dest);
    }
    #[cfg(windows)]
    {
        std::process::Command::new(dest)
            .spawn()
            .map_err(|e| format!("Downloaded and verified the update but could not start the installer: {}", e))?;
        exit_soon(app);
        return Ok("installer");
    }
    #[cfg(target_os = "linux")]
    {
        if lower.ends_with(".deb") {
            std::process::Command::new("xdg-open")
                .arg(dest)
                .spawn()
                .map_err(|e| format!("Downloaded and verified the update but could not open it with your software center: {}", e))?;
            return Ok("deb");
        }
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(dest, std::fs::Permissions::from_mode(0o755));
        std::process::Command::new(dest)
            .spawn()
            .map_err(|e| format!("Downloaded and verified the update but could not start it: {}", e))?;
        exit_soon(app);
        return Ok("appimage");
    }
    #[allow(unreachable_code)]
    Err("Automatic updates are not available on this platform.".into())
}

/// Close ZipRAR shortly after the update starts, giving the UI a
/// moment to show its "installer started" message first.
fn exit_soon(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(1600));
        app.exit(0);
    });
}

/* Portable apply: extract the verified portable zip to a staging
   folder, then a small updater script waits for ZipRAR to close,
   backs up the current folder, copies the new files over it,
   restarts ZipRAR, and removes the staging folder. A failed copy
   restores the backup and restarts the old version. */

fn find_staged_exe(staging: &std::path::Path) -> Option<std::path::PathBuf> {
    let direct = staging.join("ZipRAR.exe");
    if direct.is_file() {
        return Some(direct);
    }
    let nested = staging.join("ZipRAR").join("ZipRAR.exe");
    if nested.is_file() {
        return Some(nested);
    }
    None
}

fn bat_escape(path: &std::path::Path) -> String {
    // In a .bat file, % starts a variable; doubling it keeps paths literal.
    path.to_string_lossy().replace('%', "%%")
}

fn portable_updater_script(
    pid: u32,
    staged_root: &std::path::Path,
    app_dir: &std::path::Path,
    backup_dir: &std::path::Path,
    staging_dir: &std::path::Path,
) -> String {
    let staged = bat_escape(staged_root);
    let appdir = bat_escape(app_dir);
    let backup = bat_escape(backup_dir);
    let staging = bat_escape(staging_dir);
    format!(
        "@echo off\r\n\
         setlocal\r\n\
         powershell -NoProfile -Command \"try {{ Wait-Process -Id {pid} -Timeout 180 }} catch {{}}\" >NUL 2>&1\r\n\
         robocopy \"{appdir}\" \"{backup}\" /E /R:5 /W:1 /NFL /NDL /NJH /NJS >NUL\r\n\
         robocopy \"{staged}\" \"{appdir}\" /E /R:10 /W:1 /NFL /NDL /NJH /NJS >NUL\r\n\
         if errorlevel 8 goto restore\r\n\
         start \"\" \"{appdir}\\ZipRAR.exe\"\r\n\
         rmdir /S /Q \"{staging}\" >NUL 2>&1\r\n\
         goto done\r\n\
         :restore\r\n\
         robocopy \"{backup}\" \"{appdir}\" /E /R:10 /W:1 /NFL /NDL /NJH /NJS >NUL\r\n\
         start \"\" \"{appdir}\\ZipRAR.exe\"\r\n\
         :done\r\n\
         (goto) 2>nul & del \"%~f0\"\r\n"
    )
}

fn apply_portable_update(app: &AppHandle, zip_path: &std::path::Path) -> Result<&'static str, String> {
    if !cfg!(windows) {
        return Err("The portable update package can only be applied on Windows.".into());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let app_dir = exe
        .parent()
        .ok_or_else(|| "Could not find the ZipRAR folder.".to_string())?
        .to_path_buf();
    let dir = update_dir();
    let staging = dir.join("portable-staging");
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    let opts = archiver_engine::ExtractOptions {
        dest: staging.clone(),
        conflict: archiver_engine::ConflictPolicy::Replace,
        ..Default::default()
    };
    let mut progress = |_p: archiver_engine::Progress| archiver_engine::Control::Continue;
    let mut conflict = |_p: &std::path::Path| archiver_engine::ConflictDecision::Replace;
    let report = archiver_engine::extract(zip_path, &opts, &mut progress, &mut conflict)
        .map_err(|e| format!("The downloaded update could not be unpacked, so nothing was changed: {}", e))?;
    if !report.failed.is_empty() {
        let _ = std::fs::remove_dir_all(&staging);
        return Err("The downloaded update could not be unpacked completely, so nothing was changed. Try again.".into());
    }
    let staged_exe = find_staged_exe(&staging).ok_or_else(|| {
        let _ = std::fs::remove_dir_all(&staging);
        "The downloaded update did not contain ZipRAR, so nothing was changed.".to_string()
    })?;
    let staged_root = staged_exe
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| staging.clone());
    let backup_dir = dir.join(format!("backup-v{}", env!("CARGO_PKG_VERSION")));
    let _ = std::fs::remove_dir_all(&backup_dir);
    let script_path = dir.join("ziprar-portable-update.bat");
    let script = portable_updater_script(
        std::process::id(),
        &staged_root,
        &app_dir,
        &backup_dir,
        &staging,
    );
    std::fs::write(&script_path, script).map_err(|e| e.to_string())?;
    std::process::Command::new("cmd")
        .args(["/C", "start", "", "/min"])
        .arg(&script_path)
        .spawn()
        .map_err(|e| format!("Downloaded and verified the update but could not start it: {}", e))?;
    exit_soon(app);
    Ok("portable")
}

async fn tokio_sleep() {
    std::thread::sleep(std::time::Duration::from_millis(150));
}

#[cfg(test)]
mod update_install_tests {
    use super::*;

    #[test]
    fn asset_name_is_sanitized() {
        assert_eq!(
            sanitize_asset_name("ZipRAR.by.CJVFX_0.2.4_x64-setup.exe").unwrap(),
            "ZipRAR.by.CJVFX_0.2.4_x64-setup.exe"
        );
        assert_eq!(sanitize_asset_name("../../evil.exe").unwrap(), "evil.exe");
        assert_eq!(sanitize_asset_name("a/b/ZipRAR-portable.zip").unwrap(), "ZipRAR-portable.zip");
        assert!(sanitize_asset_name("").is_err());
        assert!(sanitize_asset_name("notes.txt").is_err());
        assert!(sanitize_asset_name("..").is_err());
    }


    #[test]
    fn install_update_args_accept_camel_case() {
        let args: InstallUpdateArgs = serde_json::from_value(serde_json::json!({
            "downloadUrl": "https://github.com/ceejvfx/ziprar/releases/download/v0.3.1/x.exe",
            "assetName": "x.exe",
            "expectedSize": 123,
            "expectedDigest": "sha256:abc"
        }))
        .unwrap();
        assert!(args.download_url.ends_with("/x.exe"));
        assert_eq!(args.asset_name, "x.exe");
        assert_eq!(args.expected_size, Some(123));
        assert_eq!(args.expected_digest.as_deref(), Some("sha256:abc"));
    }

    #[test]
    fn install_update_args_accept_snake_case() {
        // The exact spelling older UI builds used; this used to
        // fail with "missing required key downloadUrl".
        let args: InstallUpdateArgs = serde_json::from_value(serde_json::json!({
            "download_url": "https://github.com/ceejvfx/ziprar/releases/download/v0.3.1/x.exe",
            "asset_name": "x.exe",
            "expected_size": 123,
            "expected_digest": "sha256:abc"
        }))
        .unwrap();
        assert!(args.download_url.ends_with("/x.exe"));
        assert_eq!(args.asset_name, "x.exe");
        assert_eq!(args.expected_size, Some(123));
    }

    #[test]
    fn install_update_args_accept_both_spellings_and_reject_missing() {
        let args: InstallUpdateArgs = serde_json::from_value(serde_json::json!({
            "downloadUrl": "https://github.com/a.exe",
            "download_url": "https://github.com/a.exe",
            "assetName": "a.exe",
            "asset_name": "a.exe",
            "expectedSize": null,
            "expectedDigest": null
        }))
        .unwrap();
        assert_eq!(args.asset_name, "a.exe");
        assert_eq!(args.expected_size, None);
        let missing: Result<InstallUpdateArgs, _> =
            serde_json::from_value(serde_json::json!({ "assetName": "a.exe" }));
        assert!(missing.is_err());
        let empty: Result<InstallUpdateArgs, _> = serde_json::from_value(
            serde_json::json!({ "downloadUrl": "", "assetName": "a.exe" }),
        );
        assert!(empty.is_err());
    }

    #[test]
    fn download_url_must_be_github_https() {
        assert!(validate_download_url("https://github.com/ceejvfx/ziprar/releases/download/v0.2.4/x.exe").is_ok());
        assert!(validate_download_url("https://objects.githubusercontent.com/x").is_ok());
        assert!(validate_download_url("http://github.com/x.exe").is_err());
        assert!(validate_download_url("https://evil.example.com/x.exe").is_err());
        assert!(validate_download_url("not a url").is_err());
    }

    #[test]
    fn digest_parsing() {
        let hex = "a".repeat(64);
        assert_eq!(parse_digest(&format!("sha256:{}", hex)).as_deref(), Some(hex.as_str()));
        assert_eq!(parse_digest(&hex).as_deref(), Some(hex.as_str()));
        assert_eq!(parse_digest(""), None);
        assert_eq!(parse_digest("sha256:xyz"), None);
    }

    #[test]
    fn verify_checks_size_and_hash() {
        let dir = std::env::temp_dir().join(format!("ziprar-verify-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("update.bin");
        std::fs::write(&file, b"hello update").unwrap();
        let hash = archiver_engine::checksum_file(&file, archiver_engine::ChecksumAlgo::Sha256).unwrap();
        assert!(verify_download_file(&file, 12, &format!("sha256:{}", hash)).is_ok());
        assert!(verify_download_file(&file, 0, "").is_ok());
        assert!(verify_download_file(&file, 99, "").is_err());
        assert!(verify_download_file(&file, 12, &format!("sha256:{}", "b".repeat(64))).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn portable_script_waits_backs_up_and_relaunches() {
        let script = portable_updater_script(
            4242,
            std::path::Path::new(r"C:\Temp\ziprar-update\portable-staging"),
            std::path::Path::new(r"C:\Users\Carl\ZipRAR"),
            std::path::Path::new(r"C:\Temp\ziprar-update\backup-v0.2.3"),
            std::path::Path::new(r"C:\Temp\ziprar-update\portable-staging"),
        );
        assert!(script.contains("Wait-Process -Id 4242"));
        assert!(script.contains(r#"robocopy "C:\Users\Carl\ZipRAR" "C:\Temp\ziprar-update\backup-v0.2.3""#));
        assert!(script.contains(r#"start "" "C:\Users\Carl\ZipRAR\ZipRAR.exe""#));
        assert!(script.contains(":restore"));
    }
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
