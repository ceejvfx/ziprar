use crate::state::Settings;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Schedule {
    pub id: String,
    pub name: String,
    pub folder: String,
    pub out: String,
    pub cron: String,
}

pub fn apply_integration(settings: &Settings) {
    #[cfg(windows)]
    {
        if settings.context_menu {
            let _ = win::install_context_menu();
        } else {
            let _ = win::remove_context_menu();
        }
        if settings.file_associations {
            let _ = win::install_associations();
        } else {
            let _ = win::remove_associations();
        }
    }
    #[cfg(target_os = "linux")]
    {
        if settings.context_menu {
            let _ = linux::install_context_menu();
        } else {
            let _ = linux::remove_context_menu();
        }
        // File associations on Linux ship via the .desktop MimeType
        // entries in the bundle; the toggle only records preference.
        let _ = settings.file_associations;
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = settings;
    }
}

pub fn scan_path(path: &str) -> serde_json::Value {
    #[cfg(windows)]
    {
        let candidates = [
            "C:\\Program Files\\Windows Defender\\MpCmdRun.exe",
            "C:\\Program Files (x86)\\Windows Defender\\MpCmdRun.exe",
        ];
        for c in candidates {
            if std::path::Path::new(c).exists() {
                let out = std::process::Command::new(c)
                    .args(["-Scan", "-ScanType", "3", "-File", path])
                    .output();
                return match out {
                    Ok(o) => serde_json::json!({
                        "ok": o.status.success() || o.status.code() == Some(0),
                        "message": String::from_utf8_lossy(&o.stdout).lines().last().unwrap_or("Scan finished.").to_string()
                    }),
                    Err(e) => serde_json::json!({"ok": false, "message": format!("Could not run Windows Defender: {}", e)}),
                };
            }
        }
        serde_json::json!({"ok": false, "message": "Windows Defender (MpCmdRun.exe) was not found on this PC."})
    }
    #[cfg(target_os = "linux")]
    {
        let out = std::process::Command::new("clamscan")
            .args(["-r", "--no-summary", path])
            .output();
        match out {
            Ok(o) => serde_json::json!({
                "ok": o.status.success(),
                "message": if o.status.success() { "ClamAV scan finished: no threats found.".to_string() } else { "ClamAV reported findings or an error. Check the scan output in a terminal.".to_string() }
            }),
            Err(_) => serde_json::json!({"ok": false, "message": "ClamAV (clamscan) is not installed. Install clamav to enable scanning."}),
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = path;
        serde_json::json!({"ok": false, "message": "Scanning is not supported on this platform."})
    }
}

// ---- Backup scheduler (feature 50) ---------------------------------------

fn schedules_file() -> std::path::PathBuf {
    crate::state::data_dir().join("schedules.json")
}

pub fn list_schedules() -> Vec<Schedule> {
    std::fs::read_to_string(schedules_file())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn save_schedules(list: &[Schedule]) {
    if let Ok(t) = serde_json::to_string_pretty(list) {
        let _ = std::fs::write(schedules_file(), t);
    }
}

pub fn create_schedule(name: &str, folder: &str, out: &str, cron: &str) -> Result<Schedule, String> {
    let id = format!("ziprar-backup-{}", name.to_lowercase().replace(' ', "-"));
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let cmd = format!(
        "\"{}\" create \"{}\" \"{}\"",
        exe.to_string_lossy(),
        out,
        folder
    );
    #[cfg(windows)]
    {
        // cron field carries a simple daily time "HH:MM" on Windows.
        let time = if cron.len() == 5 { cron } else { "21:00" };
        let status = std::process::Command::new("schtasks")
            .args([
                "/Create", "/TN", &id, "/TR", &cmd, "/SC", "DAILY", "/ST", time, "/F",
            ])
            .status()
            .map_err(|e| e.to_string())?;
        if !status.success() {
            return Err("Windows Task Scheduler refused the task.".into());
        }
    }
    #[cfg(target_os = "linux")]
    {
        // systemd user timer; cron is a systemd OnCalendar expression.
        let dir = dirs::config_dir()
            .ok_or("no config dir")?
            .join("systemd/user");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let service = format!(
            "[Unit]\nDescription=ZipRAR by CJVFX backup {}\n\n[Service]\nType=oneshot\nExecStart={}\n",
            name, cmd
        );
        let timer = format!(
            "[Unit]\nDescription=ZipRAR by CJVFX backup timer {}\n\n[Timer]\nOnCalendar={}\nPersistent=true\n\n[Install]\nWantedBy=timers.target\n",
            name,
            if cron.is_empty() { "daily" } else { cron }
        );
        std::fs::write(dir.join(format!("{}.service", id)), service).map_err(|e| e.to_string())?;
        std::fs::write(dir.join(format!("{}.timer", id)), timer).map_err(|e| e.to_string())?;
        let _ = std::process::Command::new("systemctl")
            .args(["--user", "daemon-reload"])
            .status();
        let status = std::process::Command::new("systemctl")
            .args(["--user", "enable", "--now", &format!("{}.timer", id)])
            .status()
            .map_err(|e| e.to_string())?;
        if !status.success() {
            return Err("systemd user timer could not be enabled.".into());
        }
    }
    let s = Schedule {
        id: id.clone(),
        name: name.to_string(),
        folder: folder.to_string(),
        out: out.to_string(),
        cron: cron.to_string(),
    };
    let mut list = list_schedules();
    list.retain(|x| x.id != id);
    list.push(s.clone());
    save_schedules(&list);
    Ok(s)
}

pub fn remove_schedule(id: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("schtasks")
            .args(["/Delete", "/TN", id, "/F"])
            .status();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = std::process::Command::new("systemctl")
            .args(["--user", "disable", "--now", &format!("{}.timer", id)])
            .status();
        if let Some(dir) = dirs::config_dir().map(|d| d.join("systemd/user")) {
            let _ = std::fs::remove_file(dir.join(format!("{}.timer", id)));
            let _ = std::fs::remove_file(dir.join(format!("{}.service", id)));
        }
        let _ = std::process::Command::new("systemctl")
            .args(["--user", "daemon-reload"])
            .status();
    }
    let mut list = list_schedules();
    list.retain(|x| x.id != id);
    save_schedules(&list);
    Ok(())
}


/// Archive extensions that get Explorer verbs (matches the formats
/// the engine opens).
pub const ARCHIVE_EXTS: [&str; 8] = [".zip", ".rar", ".7z", ".tar", ".gz", ".bz2", ".xz", ".tgz"];

/// One Explorer verb: (registry key under Software\Classes, label,
/// command line). Pure and platform-independent so the exact
/// command lines are unit-tested everywhere.
pub struct ShellVerb {
    pub key: String,
    pub label: &'static str,
    pub command: String,
}

pub fn context_menu_verbs(exe: &str) -> Vec<ShellVerb> {
    let mut verbs = Vec::new();
    for ext in ARCHIVE_EXTS {
        let base = format!("SystemFileAssociations\\{}\\shell", ext);
        verbs.push(ShellVerb {
            key: format!("{}\\ZipRARExtractHere", base),
            label: "Extract here via ZipRAR",
            command: format!("\"{}\" extract-here --gui \"%1\"", exe),
        });
        verbs.push(ShellVerb {
            key: format!("{}\\ZipRARExtractToFolder", base),
            label: "Extract to folder via ZipRAR",
            command: format!("\"{}\" extract-to --gui \"%1\"", exe),
        });
        verbs.push(ShellVerb {
            key: format!("{}\\ZipRAROpen", base),
            label: "Open with ZipRAR",
            command: format!("\"{}\" \"%1\"", exe),
        });
        verbs.push(ShellVerb {
            key: format!("{}\\ZipRARTest", base),
            label: "Test archive via ZipRAR",
            command: format!("\"{}\" test --gui \"%1\"", exe),
        });
    }
    verbs.push(ShellVerb {
        key: "*\\shell\\ZipRARAdd".to_string(),
        label: "Add to archive via ZipRAR",
        command: format!("\"{}\" add \"%1\"", exe),
    });
    verbs.push(ShellVerb {
        key: "Directory\\shell\\ZipRARAdd".to_string(),
        label: "Add to archive via ZipRAR",
        command: format!("\"{}\" add \"%1\"", exe),
    });
    verbs
}

/// Where an Explorer extract lands: "here" = the archive's folder;
/// "folder" = a new folder named after the archive beside it.
pub fn explorer_extract_dest(mode: &str, archive: &std::path::Path) -> std::path::PathBuf {
    let parent = archive.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    if mode == "folder" {
        parent.join(archive.file_stem().unwrap_or_default())
    } else {
        parent
    }
}

#[cfg(test)]
mod verb_tests {
    use super::*;

    #[test]
    fn verbs_cover_all_archive_extensions() {
        let verbs = context_menu_verbs("C:\\Program Files\\ZipRAR by CJVFX\\ZipRAR.exe");
        for ext in ARCHIVE_EXTS {
            assert!(
                verbs.iter().any(|v| v.key.contains(ext) && v.label == "Extract here via ZipRAR"),
                "missing Extract here for {ext}"
            );
        }
        assert!(verbs.iter().any(|v| v.key == "*\\shell\\ZipRARAdd"));
        assert!(verbs.iter().any(|v| v.key == "Directory\\shell\\ZipRARAdd"));
    }

    #[test]
    fn command_lines_quote_exe_and_target() {
        let verbs = context_menu_verbs("C:\\Program Files\\ZipRAR by CJVFX\\ZipRAR.exe");
        let here = verbs.iter().find(|v| v.label == "Extract here via ZipRAR").unwrap();
        assert_eq!(
            here.command,
            "\"C:\\Program Files\\ZipRAR by CJVFX\\ZipRAR.exe\" extract-here --gui \"%1\""
        );
        // Every command must keep the target quoted so paths with
        // spaces arrive as one argument.
        for v in &verbs {
            assert!(v.command.contains("\"%1\""), "unquoted target in {}", v.command);
        }
    }

    #[test]
    fn extract_dest_here_and_folder() {
        let a = std::path::Path::new("/home/carl/Downloads/My Game Backup.zip");
        assert_eq!(explorer_extract_dest("here", a), std::path::PathBuf::from("/home/carl/Downloads"));
        assert_eq!(
            explorer_extract_dest("folder", a),
            std::path::PathBuf::from("/home/carl/Downloads/My Game Backup")
        );
    }
}

#[cfg(windows)]
mod win {
    use super::{context_menu_verbs, ARCHIVE_EXTS};
    use winreg::enums::*;
    use winreg::RegKey;

    fn exe() -> String {
        std::env::current_exe()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default()
    }

    /// Per-user classes root (HKCU\Software\Classes): no admin
    /// needed, and the Settings toggle can always write here.
    fn classes() -> RegKey {
        RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey("Software\\Classes")
            .map(|(k, _)| k)
            .unwrap_or_else(|_| RegKey::predef(HKEY_CLASSES_ROOT))
    }

    pub fn install_context_menu() -> std::io::Result<()> {
        let root = classes();
        let e = exe();
        // Remove the v0.2.1 submenu layout first so upgrades do not
        // leave a duplicate "ZipRAR by CJVFX" submenu behind.
        for ext in ARCHIVE_EXTS {
            let _ = root.delete_subkey_all(format!("SystemFileAssociations\\{}\\shell\\ZipRAR", ext));
        }
        let _ = root.delete_subkey_all("*\\shell\\ZipRAR");
        let _ = root.delete_subkey_all("Directory\\shell\\ZipRAR");
        for verb in context_menu_verbs(&e) {
            let (k, _) = root.create_subkey(&verb.key)?;
            k.set_value("MUIVerb", &verb.label)?;
            k.set_value("Icon", &format!("\"{}\",0", e))?;
            // Player model: one invocation receives every selected
            // file, so multi-select extract/add works in one pass.
            k.set_value("MultiSelectModel", &"Player")?;
            let (c, _) = k.create_subkey("command")?;
            c.set_value("", &verb.command)?;
        }
        Ok(())
    }

    pub fn remove_context_menu() -> std::io::Result<()> {
        let root = classes();
        for verb in context_menu_verbs(&exe()) {
            let _ = root.delete_subkey_all(&verb.key);
        }
        // Legacy v0.2.1 submenu keys.
        for ext in ARCHIVE_EXTS {
            let _ = root.delete_subkey_all(format!("SystemFileAssociations\\{}\\shell\\ZipRAR", ext));
        }
        let _ = root.delete_subkey_all("*\\shell\\ZipRAR");
        let _ = root.delete_subkey_all("Directory\\shell\\ZipRAR");
        Ok(())
    }

    pub fn install_associations() -> std::io::Result<()> {
        let root = classes();
        let e = exe();
        let (prog, _) = root.create_subkey("ZipRAR.Archive")?;
        prog.set_value("", &"Archive (ZipRAR by CJVFX)")?;
        let (icon, _) = prog.create_subkey("DefaultIcon")?;
        icon.set_value("", &format!("\"{}\",0", e))?;
        let (cmd, _) = prog.create_subkey("shell\\open\\command")?;
        cmd.set_value("", &format!("\"{}\" \"%1\"", e))?;
        for ext in ARCHIVE_EXTS {
            let (k, _) = root.create_subkey(format!("{}\\OpenWithProgids", ext))?;
            k.set_value("ZipRAR.Archive", &"")?;
        }
        Ok(())
    }

    pub fn remove_associations() -> std::io::Result<()> {
        let root = classes();
        for ext in ARCHIVE_EXTS {
            if let Ok(k) = root.open_subkey(format!("{}\\OpenWithProgids", ext)) {
                let _ = k.delete_value("ZipRAR.Archive");
            }
        }
        let _ = root.delete_subkey_all("ZipRAR.Archive");
        Ok(())
    }
}

#[cfg(target_os = "linux")]
mod linux {
    fn exe() -> String {
        std::env::current_exe()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default()
    }

    pub fn install_context_menu() -> std::io::Result<()> {
        let e = exe();
        // Nautilus scripts (right-click > Scripts).
        if let Some(home) = dirs::home_dir() {
            let dir = home.join(".local/share/nautilus/scripts/ZipRAR by CJVFX");
            std::fs::create_dir_all(&dir)?;
            for (name, arg) in [
                ("Extract Here", "extract-here"),
                ("Extract to folder", "extract-to"),
                ("Test archive", "test"),
                ("Add to archive", "add"),
            ] {
                let script = format!(
                    "#!/bin/sh\nfor f in \"$@\"; do \"{}\" {} \"$f\"; done\n",
                    e, arg
                );
                let p = dir.join(name);
                std::fs::write(&p, script)?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755));
                }
            }
            // Dolphin service menus.
            let kdir = home.join(".local/share/kio/servicemenus");
            std::fs::create_dir_all(&kdir)?;
            let desktop = format!(
                "[Desktop Entry]\nType=Service\nServiceTypes=KonqPopupMenu/Plugin\nMimeType=application/zip;application/x-7z-compressed;application/vnd.rar;application/x-tar;application/gzip;\nActions=extractHere;extractTo;testArchive;\nX-KDE-Priority=TopLevel\n\n[Desktop Action extractHere]\nName=Extract Here (ZipRAR by CJVFX)\nExec=\"{}\" extract-here %f\n\n[Desktop Action extractTo]\nName=Extract to folder (ZipRAR by CJVFX)\nExec=\"{}\" extract-to %f\n\n[Desktop Action testArchive]\nName=Test archive (ZipRAR by CJVFX)\nExec=\"{}\" test %f\n",
                e, e, e
            );
            std::fs::write(kdir.join("ziprar.desktop"), desktop)?;
        }
        Ok(())
    }

    pub fn remove_context_menu() -> std::io::Result<()> {
        if let Some(home) = dirs::home_dir() {
            let _ = std::fs::remove_dir_all(home.join(".local/share/nautilus/scripts/ZipRAR by CJVFX"));
            let _ = std::fs::remove_file(home.join(".local/share/kio/servicemenus/ziprar.desktop"));
        }
        Ok(())
    }
}
