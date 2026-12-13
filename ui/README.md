# ZipRAR by CJVFX — Frontend (UI)

Vanilla HTML/CSS/JS, no frameworks, no build step. The Tauri 2 shell loads
these files directly (`frontendDist` should point at this `ui/` folder).

| File | What it is |
|---|---|
| `index.html` | Window chrome: title bar, menu bar, toolbar, path bar, sidebar, table/grid views, job panel, status bar, inline SVG icon sprite |
| `styles.css` | Windows 11 Fluent theme (light + dark, Mica-style translucent panels, 8px radii, accent `#2564CF` light / `#4CC2FF` dark) |
| `app.js` | All behavior: state, rendering, dialog system, jobs, shortcuts, drag & drop, Tauri bridge, demo mode |
| `fonts/InterVariable.woff2` | Inter Variable v4.1 (rsms.me), bundled locally. Font stack falls back to `"Segoe UI Variable", "Segoe UI", system-ui` if the file is missing |

## Design

"Design 5" — Windows 11 Fluent with a familiar WinRAR layout so WinRAR users
never feel lost: menu bar (File / Commands / Tools / Help), toolbar
(Add, Extract To, Test, View, Delete, Info, Game Pack, To Phone), path bar
with breadcrumb, sortable file table (Name, Size, Packed, Type, Modified),
status bar (file count, sizes, selection, "Low-space mode ready" pill).
Collapsible left sidebar: Recent Archives, Favorites, Quick actions, space-saved stats.
Table view + thumbnail grid view toggle. Light/dark follows the system
(`prefers-color-scheme`) with a manual override in Settings and a title-bar
quick toggle. Icons are inline drawn SVGs (stroke style, `currentColor`) — no emojis.

## Dialog system (modern cards only)

Carl's standing rule: no classic/static dialogs. `Dialog.open({...})` in
`app.js` renders an overlay dim + centered rounded card (20px radius),
fade/scale animation, scrollable body with pinned action bar, and pill buttons
(Primary accent / Soft / Destructive). Esc and backdrop clicks dismiss
dismissible dialogs; dialogs stack (e.g. a password prompt over Extract).
Progress dialogs are non-dismissible and offer **Hide** instead — dismissing a
dialog never cancels a running job.

Dialogs implemented: Extract options, Create archive (ZIP / 7z /
Self-extracting .exe), Password prompt, Conflict (Replace / Skip / Keep both +
apply-to-all, both files' size + date shown), Progress (bar, speed, ETA,
current file, Pause/Resume, Cancel, Hide, queue list), What's new / install
update, Settings (General, Extraction, Creation, Appearance, Integration,
Updates, About), Report a problem (Send via email / Copy / Save draft),
Game Pack (create + restore tabs), Send to phone (QR + URL + stop),
Dupe scan results (true-duplicate groups with keeper highlighted;
same-name-different-content section clearly marked "not duplicates";
similar-photos section review-only), Checksum tools (compute + verify file),
Search in archives, Benchmark results, Repair, Convert, Backup scheduler,
Archive comment editor, Archive info, Export file list, File preview
(text / image / media / binary), Test results, Job report, Mount-as-folder,
Defender/ClamAV scan result, Keyboard shortcuts, About, Error/info/confirm,
Resume-job prompt, and the first-run "Start here" welcome (shown once,
`localStorage: archiver_welcomed`).

## Tauri command contract

All backend access goes through `call(cmd, args, demoFn)` which invokes
`window.__TAURI__.core.invoke` when present. Commands called, with the exact
arg shapes the shell implements:

| Command | Args | Returns / notes |
|---|---|---|
| `open_archive` | `{path, password}` | `ArchiveInfo {format, entries:[{path,size,packed_size,is_dir,modified,method,encrypted}], comment, total_size, total_packed}`. A `needsPassword` flag or a password error triggers the password prompt and a retry |
| `pick_files` | `{multiple, directory}` | `string[]` |
| `extract` | `{path, dest, selection, password, conflict, smart, lowSpace, keepZip, deleteSource, rescue}` | `jobId`. `selection` = expanded file paths; empty = everything |
| `conflict_decide` | `{jobId, decision, applyAll}` | answers a `job-conflict` event |
| `job_pause` / `job_resume` / `job_cancel` | `{jobId}` | built dynamically as `"job_" + action` |
| `create_archive` | `{sources, out, format:'zip'\|'7z', level, password, splitSize, comment, verify, manifest}` | `jobId`. `level` 0–7 (Store…Ultra), `splitSize` in bytes (0 = single file) |
| `create_sfx` | `{sources, out, level, password}` | `{out, bytes}` — self-extracting Windows `.exe` (feature 32). Not a job; returns directly. On Linux the UI still produces the `.exe` for Windows recipients, and says so |
| `test_archive` | `{path, password}` | `{ok, entriesTested, failures:[{entry,error}]}` |
| `delete_entries` | `{path, entries, password}` | `{ok}`; UI re-opens the archive afterwards |
| `convert_archive` | `{path, outFormat, outPath, password}` | `jobId` |
| `repair_archive` | `{path, outPath}` | `{recovered, total}` |
| `read_entry_preview` | `{path, entry, password}` | `{kind:'text'\|'image'\|'media'\|'binary', text?, dataUrl?, tempPath?}`. Also used lazily for grid-view image thumbnails |
| `get_comment` / `set_comment` | `{path, comment?}` | `get_comment` may return a string or `{comment}` |
| `checksum` | `{path, algo}` | hex string (`sha256`/`sha1`/`md5`/`crc32`) |
| `verify_checksum_file` | `{path}` | `[{file, ok, expected, actual}]` |
| `dupe_scan` | `{paths}` | `jobId`; `job-done` report `{groups:[{name,hash,files,keeper,cleanName}], sameNameDifferent, sameContentDifferentName, similarPhotos:[{a,b,similarity}]}` |
| `search_archives` | `{query, scope:'recent'\|'folder', folder}` | `[{archive, entry}]` |
| `benchmark` | `{}` | `{compressMbps, decompressMbps}` |
| `game_pack_create` | `{gameDir, saveDirs, out, level, password}` | `jobId` |
| `game_pack_restore` | `{pack, gameDir, saveRoot}` | `jobId` |
| `export_file_list` | `{path, format:'csv'\|'text'}` | string, then saved via `save_text_file {suggestedName, content}` |
| `get_settings` / `save_settings` | `{settings}` | settings object merged over UI defaults |
| `get_recents` / `get_favorites` / `toggle_favorite` | `{path}` | recents `[{path,name,lastOpened}]` |
| `check_update` | `{beta}` | `{available, version, notes}`; notes are newline-separated bullets |
| `install_update` | `{}` | `jobId` with progress events |
| `send_to_phone_start` / `send_to_phone_stop` | `{paths}` | `{url, qrSvg}` — `qrSvg` is inserted as inline SVG |
| `schedules_list` / `schedule_create` / `schedule_remove` | `{name,folder,out,cron}` / `{id}` | schedules `[{id,name,folder,out,cron}]` |
| `stats` | `{}` | `{spaceSavedBytes, archivesCreated, filesExtracted}` |
| `prepare_drag_out` | `{path, entry, password}` | temp path string |
| `open_nested` | `{path, entry, password}` | `{tempPath, info}` (or a bare ArchiveInfo) |
| `mount_folder` | `{path, password}` | `{mountPath}`; "Open in Explorer" calls `reveal_path {path}` |
| `defender_scan` | `{path}` | `{ok, message}` (Defender on Windows, ClamAV on Linux) |
| `report_problem_send` | `{type, description, steps, email}` | `{mailto}` — shell opens the mailto; UI also saves a local draft |
| `resume_pending_job` | `{}` | `jobId \| null` |

Events listened to: `job-progress {jobId, doneBytes, totalBytes, currentFile,
filesDone, filesTotal, bytesPerSec}`, `job-done {jobId, report}`,
`job-conflict {jobId, file, existingSize, existingModified, newSize,
newModified}`, `resume-available`, `cli-open {paths}`.

Notes for the shell:

- `job-done` reports are rendered generically (key/value table), except
  dupe reports, which open the Dupe results dialog. Include `ok:false` +
  `cancelled:true` for cancelled jobs.
- Exit uses `plugin:window|close` with a `window.close()` fallback — wire a
  dedicated `exit_app` command if you prefer.
- Dropped files use `file.path` (Tauri webview exposes it); in a plain
  browser only the file name is available.

## Demo mode (no Tauri)

Open `index.html` in any browser: when `window.__TAURI__` is absent the UI
seeds a demo archive `game-backup.zip` (15 entries: `saves/`, `textures/`,
`mods/`, readme, config, a photo, an encrypted file…), recents, favorites,
settings (persisted to `localStorage`), and stats. Jobs are simulated with
the same event shapes the shell emits — try Extract (a conflict card appears
mid-job), Create, Game Pack, Dupe scan, Benchmark, Checksum, Send to phone.
A "Demo mode" badge shows in the title bar.

## Keyboard shortcuts

WinRAR-familiar: `Alt+E` Extract, `Alt+A` Add, `Ctrl+O` Open, `Ctrl+N` New
archive, `Ctrl+F` Search in archives, `Ctrl+A` Select all, `Enter` open
folder/preview, `Backspace` up, `Delete` delete entries (with confirm),
`F5` refresh, `Esc` close dialog, arrow keys move selection.

## Known UI limitations

- **Drag-out to the OS** is best-effort: on drag start the UI calls
  `prepare_drag_out` and sets a `DownloadURL`/`text/plain` payload. A true
  native drag (Explorer/Finder drop target) needs a Tauri drag plugin on the
  shell side to start a native drag from the returned temp path.
- Media preview in the real app points a `<video>` at the temp file via
  `file://`; if the shell prefers the asset protocol, swap that URL in
  `openPreviewDialog`.
- The Dupe dialog's "Remove extra copies" button currently confirms and
  reports; wiring it to a shell `dupe_delete` command is a shell-side TODO
  (the dialog already separates exactly what is safe to remove).
- Settings → Integration toggles (context menu, file associations, watch
  folder) persist through `save_settings`; applying them to the OS is
  shell-side work.
- The update check runs once shortly after launch when auto-check is on;
  `check_update` failures are silent unless triggered manually.
