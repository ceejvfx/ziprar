mod commands;
mod jobs;
mod lan;
mod platform;
mod state;
mod update;
mod watch;

use state::AppState;
use std::path::{Path, PathBuf};
use tauri::{Emitter, Manager};

#[cfg(windows)]
fn alloc_console() {
    unsafe {
        windows_sys::Win32::System::Console::AllocConsole();
    }
}
#[cfg(not(windows))]
fn alloc_console() {}

fn print_help() {
    println!("ZipRAR by CJVFX {}", env!("CARGO_PKG_VERSION"));
    println!("A modern, lightweight archiver for Windows and Linux.\n");
    println!("USAGE:");
    println!("  archiver [archive]                 Open an archive in the app");
    println!("  archiver extract <archive> [dest]  Extract an archive");
    println!("  archiver extract-here <archive>    Extract beside the archive");
    println!("  archiver create <out> <files...>   Create a ZIP, 7z or RAR archive");
    println!("  archiver test <archive>            Test archive integrity");
    println!("  archiver list <archive>            List archive contents");
    println!("  archiver --version                 Print version");
    println!("\nOptions for extract/create: --password <pw>  --level <0-9>  --low-space  --smart");
    println!("Create options: --format <zip|7z|rar>  --solid  --recovery  --rar-path <rar.exe>");
    println!("RAR creation uses RARLAB's Rar tool on your PC. Rar is RARLAB's product (free 40-day trial, then a licence is required by RARLAB); ZipRAR never bundles it — setup or the app can download the official installer from rarlab.com. ZipRAR itself is free.");
}

fn cli_extract(archive: &Path, dest: &Path, password: Option<String>, low_space: bool) -> i32 {
    let opts = archiver_engine::ExtractOptions {
        dest: dest.to_path_buf(),
        selection: None,
        password,
        conflict: archiver_engine::ConflictPolicy::Replace,
        smart_extract: true,
        low_space,
        keep_zip: false,
        delete_source_after: false,
        rescue: false,
        threads: 0,
        paused: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        cancelled: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        resume_from: None,
                                job_state_path: None,
    };
    let mut pcb = |p: archiver_engine::Progress| {
        if p.total_bytes > 0 {
            eprint!(
                "\r{:.0}% {}",
                (p.done_bytes as f64 / p.total_bytes as f64) * 100.0,
                p.current_file
            );
        }
        archiver_engine::Control::Continue
    };
    let mut ccb = |_e: &Path| archiver_engine::ConflictDecision::Replace;
    match archiver_engine::extract(archive, &opts, &mut pcb, &mut ccb) {
        Ok(r) => {
            eprintln!("\nExtracted {} files to {}", r.files_extracted, dest.display());
            if r.failed.is_empty() {
                0
            } else {
                for (e, m) in &r.failed {
                    eprintln!("FAILED {}: {}", e, m);
                }
                1
            }
        }
        Err(e) => {
            eprintln!("Error: {}", e);
            1
        }
    }
}

/// Returns Some(exit_code) when the invocation was handled headlessly.
fn handle_cli(args: &[String]) -> Option<i32> {
    if args.len() < 2 {
        return None;
    }
    let cmd = args[1].as_str();
    match cmd {
        "--help" | "-h" | "help" => {
            alloc_console();
            print_help();
            Some(0)
        }
        "--version" | "-V" => {
            alloc_console();
            println!("ZipRAR by CJVFX {}", env!("CARGO_PKG_VERSION"));
            Some(0)
        }
        "extract" | "extract-here" | "extract-to" => {
            alloc_console();
            let archive = match args.get(2) {
                Some(a) => PathBuf::from(a),
                None => {
                    eprintln!("Usage: archiver {} <archive> [dest]", cmd);
                    return Some(2);
                }
            };
            let mut password = None;
            let mut low_space = false;
            let mut dest: Option<PathBuf> = None;
            let mut i = 3;
            while i < args.len() {
                match args[i].as_str() {
                    "--password" => {
                        password = args.get(i + 1).cloned();
                        i += 2;
                    }
                    "--low-space" => {
                        low_space = true;
                        i += 1;
                    }
                    other => {
                        dest = Some(PathBuf::from(other));
                        i += 1;
                    }
                }
            }
            let dest = dest.unwrap_or_else(|| {
                let parent = archive.parent().map(|p| p.to_path_buf()).unwrap_or_default();
                if cmd == "extract-here" {
                    parent
                } else {
                    parent.join(archive.file_stem().unwrap_or_default())
                }
            });
            Some(cli_extract(&archive, &dest, password, low_space))
        }
        "create" => {
            alloc_console();
            // Flags may appear anywhere; the first positional is the
            // output archive, the rest are sources.
            let mut out: Option<PathBuf> = None;
            let mut password = None;
            let mut level: u8 = 6;
            let mut format_arg: Option<String> = None;
            let mut rar_path: Option<PathBuf> = None;
            let mut solid = false;
            let mut recovery = false;
            let mut sources: Vec<PathBuf> = vec![];
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--password" => {
                        password = args.get(i + 1).cloned();
                        i += 2;
                    }
                    "--level" => {
                        level = args.get(i + 1).and_then(|s| s.parse().ok()).unwrap_or(6);
                        i += 2;
                    }
                    "--format" => {
                        format_arg = args.get(i + 1).cloned();
                        i += 2;
                    }
                    "--rar-path" => {
                        rar_path = args.get(i + 1).map(PathBuf::from);
                        i += 2;
                    }
                    "--solid" => {
                        solid = true;
                        i += 1;
                    }
                    "--recovery" => {
                        recovery = true;
                        i += 1;
                    }
                    other => {
                        if out.is_none() {
                            out = Some(PathBuf::from(other));
                        } else {
                            sources.push(PathBuf::from(other));
                        }
                        i += 1;
                    }
                }
            }
            let out = match out {
                Some(o) => o,
                None => {
                    eprintln!("Usage: archiver create <out.zip|out.7z|out.rar> <files...>");
                    return Some(2);
                }
            };
            if sources.is_empty() {
                eprintln!("Nothing to add. Usage: archiver create <out> <files...>");
                return Some(2);
            }
            let format = match format_arg.as_deref() {
                Some("7z") => archiver_engine::CreateFormat::SevenZ,
                Some("rar") => archiver_engine::CreateFormat::Rar,
                Some("zip") => archiver_engine::CreateFormat::Zip,
                Some(other) => {
                    eprintln!("Unknown format '{other}'. Use zip, 7z or rar.");
                    return Some(2);
                }
                None => match out.extension().and_then(|e| e.to_str()) {
                    Some("7z") => archiver_engine::CreateFormat::SevenZ,
                    Some("rar") => archiver_engine::CreateFormat::Rar,
                    _ => archiver_engine::CreateFormat::Zip,
                },
            };
            if format == archiver_engine::CreateFormat::Rar {
                match archiver_engine::find_rar_tool(rar_path.as_deref()) {
                    Ok(tool) => eprintln!("Using RARLAB's Rar: {}", tool.display()),
                    Err(e) => {
                        eprintln!("Error: {e}");
                        return Some(1);
                    }
                }
            }
            let opts = archiver_engine::CreateOptions {
                format,
                level,
                password,
                split_size: None,
                comment: None,
                verify_after: true,
                manifest_sidecar: false,
                rar_tool: rar_path,
                solid,
                recovery_record: recovery,
                encrypt_headers: true,
                threads: 0,
                paused: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
                cancelled: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            };
            let mut pcb = |_p: archiver_engine::Progress| archiver_engine::Control::Continue;
            match archiver_engine::create_archive(&sources, &out, &opts, &mut pcb) {
                Ok(r) => {
                    println!(
                        "Created {} ({} files, {} bytes)",
                        out.display(),
                        r.files_added,
                        r.bytes_out
                    );
                    Some(0)
                }
                Err(e) => {
                    eprintln!("Error: {}", e);
                    Some(1)
                }
            }
        }
        "test" => {
            alloc_console();
            let archive = match args.get(2) {
                Some(a) => PathBuf::from(a),
                None => {
                    eprintln!("Usage: archiver test <archive>");
                    return Some(2);
                }
            };
            match archiver_engine::test_archive(&archive, None) {
                Ok(r) => {
                    if r.ok {
                        println!("OK: {} entries tested, no errors.", r.entries_tested);
                        Some(0)
                    } else {
                        for (e, m) in &r.failures {
                            println!("FAILED {}: {}", e, m);
                        }
                        Some(1)
                    }
                }
                Err(e) => {
                    eprintln!("Error: {}", e);
                    Some(1)
                }
            }
        }
        "list" => {
            alloc_console();
            let archive = match args.get(2) {
                Some(a) => PathBuf::from(a),
                None => {
                    eprintln!("Usage: archiver list <archive>");
                    return Some(2);
                }
            };
            match archiver_engine::list_archive(&archive, None) {
                Ok(info) => {
                    for e in &info.entries {
                        println!("{}\t{}\t{}", e.path, e.size, e.packed_size);
                    }
                    println!("{} entries, {} bytes total", info.entries.len(), info.total_size);
                    Some(0)
                }
                Err(e) => {
                    eprintln!("Error: {}", e);
                    Some(1)
                }
            }
        }
        _ => None, // fall through to GUI (file paths, "add", etc.)
    }
}

/// Legacy builds bundle the WebView2 Fixed Version Runtime 109
/// beside the executable. Point WebView2 at it when present so
/// Windows 7/8 machines (and portable installs) work without a
/// system WebView2. No-op when no bundled runtime exists.
#[cfg(windows)]
fn prefer_bundled_webview2() {
    if std::env::var_os("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER").is_some() {
        return;
    }
    let Ok(exe) = std::env::current_exe() else { return };
    let Some(dir) = exe.parent() else { return };
    if dir.join("msedgewebview2.exe").is_file() {
        std::env::set_var("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER", dir);
        return;
    }
    for name in ["webview2-fixed", "WebView2", "fixed-runtime"] {
        let cand = dir.join(name);
        if cand.join("msedgewebview2.exe").is_file() {
            std::env::set_var("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER", &cand);
            return;
        }
        // One level deep (version subfolder layouts).
        if let Ok(rd) = std::fs::read_dir(&cand) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() && p.join("msedgewebview2.exe").is_file() {
                    std::env::set_var("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER", &p);
                    return;
                }
            }
        }
    }
}
#[cfg(not(windows))]
fn prefer_bundled_webview2() {}

/// Explorer right-click verbs pass `--gui`: the extraction runs in
/// the app window (progress, password prompt, conflict dialogs)
/// instead of a console. Returns (mode, paths) for GUI verbs.
fn gui_verb(args: &[String]) -> Option<(String, Vec<String>)> {
    let cmd = args.get(1)?.as_str();
    if !args.iter().any(|a| a == "--gui") {
        return None;
    }
    let mode = match cmd {
        "extract-here" => "here",
        "extract-to" => "folder",
        "test" => "test",
        _ => return None,
    };
    let paths: Vec<String> = args
        .iter()
        .skip(2)
        .filter(|a| !a.starts_with('-'))
        .cloned()
        .collect();
    if paths.is_empty() {
        return None;
    }
    Some((mode.to_string(), paths))
}

#[cfg(test)]
mod gui_verb_tests {
    use super::gui_verb;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn extract_here_gui_collects_all_selected_paths() {
        let a = args(&["ZipRAR.exe", "extract-here", "--gui", "C:\\My Files\\a b.zip", "D:\\c.zip"]);
        let (mode, paths) = gui_verb(&a).unwrap();
        assert_eq!(mode, "here");
        assert_eq!(paths, vec!["C:\\My Files\\a b.zip", "D:\\c.zip"]);
    }

    #[test]
    fn extract_to_and_test_modes() {
        assert_eq!(gui_verb(&args(&["x", "extract-to", "--gui", "a.zip"])).unwrap().0, "folder");
        assert_eq!(gui_verb(&args(&["x", "test", "--gui", "a.zip"])).unwrap().0, "test");
    }

    #[test]
    fn headless_cli_is_not_a_gui_verb() {
        assert!(gui_verb(&args(&["x", "extract-here", "a.zip"])).is_none());
        assert!(gui_verb(&args(&["x", "extract", "a.zip", "out"])).is_none());
        assert!(gui_verb(&args(&["x", "extract-here", "--gui"])).is_none());
    }
}

pub fn run() {
    prefer_bundled_webview2();
    let args: Vec<String> = std::env::args().collect();
    let gui = gui_verb(&args);
    if gui.is_none() {
        if let Some(code) = handle_cli(&args) {
            std::process::exit(code);
        }
    }
    let cli_paths: Vec<String> = if gui.is_some() {
        vec![]
    } else {
        args.iter()
            .skip(1)
            .filter(|a| !a.starts_with('-'))
            .cloned()
            .collect()
    };
    let cli_add = args.get(1).map(|a| a == "add").unwrap_or(false);

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(AppState::new())
        .setup(move |app| {
            let handle = app.handle().clone();
            watch::start(&handle);
            // Keep Explorer integration in sync with the saved
            // settings on every launch (the installer registers the
            // verbs; this re-asserts the user's toggle).
            if let Some(state) = handle.try_state::<AppState>() {
                let settings = state.persist.lock().unwrap().settings.clone();
                platform::apply_integration(&settings);
            }
            if let Some((mode, paths)) = gui.clone() {
                // Stash for the frontend to pull after init; the
                // emits below cover the fast-load case.
                if let Some(st) = handle.try_state::<state::AppState>() {
                    *st.pending_cli.lock().unwrap() = Some(if mode == "test" {
                        serde_json::json!({"kind": "test", "path": paths[0]})
                    } else {
                        serde_json::json!({"kind": "extract", "paths": paths, "mode": mode})
                    });
                }
                let h = handle.clone();
                std::thread::spawn(move || {
                    // The webview may still be loading when the first
                    // emit fires; repeat a few times. The frontend
                    // dedupes identical payloads.
                    for delay in [600u64, 2500, 6000] {
                        std::thread::sleep(std::time::Duration::from_millis(delay));
                        if mode == "test" {
                            let _ = h.emit("cli-test", serde_json::json!({"path": paths[0]}));
                        } else {
                            let _ = h.emit(
                                "cli-extract",
                                serde_json::json!({"paths": paths, "mode": mode}),
                            );
                        }
                    }
                });
            }
            if !cli_paths.is_empty() {
                if let Some(st) = handle.try_state::<state::AppState>() {
                    *st.pending_cli.lock().unwrap() = Some(
                        serde_json::json!({"kind": "open", "paths": cli_paths, "add": cli_add}),
                    );
                }
                let paths = cli_paths.clone();
                let h = handle.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(600));
                    let _ = h.emit(
                        "cli-open",
                        serde_json::json!({"paths": paths, "add": cli_add}),
                    );
                });
            }
            if let Some(state) = handle.try_state::<AppState>() {
                if jobs::load_pending(&state.data_dir).is_some() {
                    let h = handle.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(800));
                        let _ = h.emit("resume-available", serde_json::json!({}));
                    });
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::open_archive,
            commands::pick_files,
            commands::extract,
            commands::create_archive,
            commands::rar_tool_status,
            commands::set_rar_tool_path,
            commands::job_pause,
            commands::job_resume,
            commands::job_cancel,
            commands::conflict_decide,
            commands::test_archive,
            commands::delete_entries,
            commands::convert_archive,
            commands::repair_archive,
            commands::read_entry_preview,
            commands::get_comment,
            commands::set_comment,
            commands::checksum,
            commands::verify_checksum_file,
            commands::dupe_scan,
            commands::search_archives,
            commands::benchmark,
            commands::game_pack_create,
            commands::game_pack_restore,
            commands::export_file_list,
            commands::save_text_file,
            commands::get_settings,
            commands::save_settings,
            commands::get_recents,
            commands::get_favorites,
            commands::toggle_favorite,
            commands::stats,
            commands::prepare_drag_out,
            commands::open_nested,
            commands::mount_folder,
            commands::reveal_path,
            commands::defender_scan,
            commands::report_problem_send,
            commands::resume_pending_job,
            commands::dismiss_pending_job,
            commands::app_version,
            commands::take_pending_cli,
            commands::create_sfx,
            commands::dupe_delete,
            update::check_update,
            update::install_update,
            update::download_count,
            update::install_rar,
            lan::send_to_phone_start,
            lan::send_to_phone_stop,
            schedules_list,
            schedule_create,
            schedule_remove,
        ])
        .run(tauri::generate_context!())
        .expect("error while running ZipRAR by CJVFX");
}

#[tauri::command]
fn schedules_list() -> Vec<platform::Schedule> {
    platform::list_schedules()
}

#[tauri::command]
fn schedule_create(name: String, folder: String, out: String, cron: String) -> Result<platform::Schedule, String> {
    platform::create_schedule(&name, &folder, &out, &cron)
}

#[tauri::command]
fn schedule_remove(id: String) -> Result<bool, String> {
    platform::remove_schedule(&id).map(|_| true)
}
