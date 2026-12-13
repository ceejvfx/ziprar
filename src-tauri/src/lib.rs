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
    println!("  archiver create <out> <files...>   Create a ZIP or 7z archive");
    println!("  archiver test <archive>            Test archive integrity");
    println!("  archiver list <archive>            List archive contents");
    println!("  archiver --version                 Print version");
    println!("\nOptions for extract/create: --password <pw>  --level <0-9>  --low-space  --smart");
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
            let out = match args.get(2) {
                Some(a) => PathBuf::from(a),
                None => {
                    eprintln!("Usage: archiver create <out.zip|out.7z> <files...>");
                    return Some(2);
                }
            };
            let mut password = None;
            let mut level: u8 = 6;
            let mut sources: Vec<PathBuf> = vec![];
            let mut i = 3;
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
                    other => {
                        sources.push(PathBuf::from(other));
                        i += 1;
                    }
                }
            }
            if sources.is_empty() {
                eprintln!("Nothing to add. Usage: archiver create <out> <files...>");
                return Some(2);
            }
            let format = if out.extension().map(|e| e == "7z").unwrap_or(false) {
                archiver_engine::CreateFormat::SevenZ
            } else {
                archiver_engine::CreateFormat::Zip
            };
            let opts = archiver_engine::CreateOptions {
                format,
                level,
                password,
                split_size: None,
                comment: None,
                verify_after: true,
                manifest_sidecar: false,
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

pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(code) = handle_cli(&args) {
        std::process::exit(code);
    }
    let cli_paths: Vec<String> = args
        .iter()
        .skip(1)
        .filter(|a| !a.starts_with('-'))
        .cloned()
        .collect();
    let cli_add = args.get(1).map(|a| a == "add").unwrap_or(false);

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(AppState::new())
        .setup(move |app| {
            let handle = app.handle().clone();
            watch::start(&handle);
            if !cli_paths.is_empty() {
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
            commands::create_sfx,
            commands::dupe_delete,
            update::check_update,
            update::install_update,
            update::download_count,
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
