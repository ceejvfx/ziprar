<p align="center"><img src="docs/images/ziprar-icon.png" width="110" alt="ZipRAR logo: violet archive books with a zipper"></p>

# ZipRAR by CJVFX

**ZipRAR is a free archive extractor, compressor and file archiver for Windows 7, 8, 8.1, 10, 11 and Linux.** Unzip, unrar, open, extract, compress, password-protect, split, test, repair and convert **ZIP, RAR, 7z, TAR, TAR.GZ, TGZ, GZ, BZ2 and XZ** archives — a free, open-source **WinRAR alternative** and **7-Zip alternative** with a familiar WinRAR-style layout, the CJVFX AMOLED Purple Dark design, low-space extraction, and no trial nags.

Website and guides: https://ceejvfx.github.io/ziprar/ · [Extract RAR free](https://ceejvfx.github.io/ziprar/guides/extract-rar-free.html) · [Extract ZIP, 7z and TAR](https://ceejvfx.github.io/ziprar/guides/extract-zip-7z-tar.html) · [Password, split and repair archives](https://ceejvfx.github.io/ziprar/guides/password-split-repair-archives.html) · [ZipRAR vs WinRAR vs 7-Zip comparison](https://ceejvfx.github.io/ziprar/guides/ziprar-vs-winrar-vs-7zip.html) · [Free WinRAR alternative comparison](https://ceejvfx.github.io/ziprar/guides/winrar-alternative.html) · [Password-protect a ZIP file](https://ceejvfx.github.io/ziprar/guides/password-protect-zip.html) · [Open a 7z file on Windows](https://ceejvfx.github.io/ziprar/guides/open-7z-file-windows.html) · [Extract on a nearly full disk](https://ceejvfx.github.io/ziprar/guides/low-disk-space.html)

> ISO disc-image extraction is not supported in the current release; ZipRAR focuses on ZIP, RAR, 7z, TAR and the compressed formats listed above.

## Download

Get v0.3.1 from the [Releases](https://github.com/ceejvfx/ziprar/releases/tag/v0.3.1) page. Pick the build for your Windows version: the **standard build** for Windows 10/11, or the **Legacy build** for Windows 7 SP1, 8 and 8.1. Most PCs: 64-bit — choose a 32-bit Legacy download only if your PC runs 32-bit Windows.

| Platform | Download | Notes |
|---|---|---|
| Windows 10 / 11 | [ZipRAR.by.CJVFX_0.3.1_x64-setup.exe](https://github.com/ceejvfx/ziprar/releases/download/v0.3.1/ZipRAR.by.CJVFX_0.3.1_x64-setup.exe) | Recommended. Standard installer (64-bit); WebView2 bootstrapper included. |
| Windows 10 / 11 | [ZipRAR-portable.zip](https://github.com/ceejvfx/ziprar/releases/download/v0.3.1/ZipRAR-portable.zip) | Portable, no install; settings stay beside the exe. |
| Windows 7 / 8 / 8.1 — Legacy | [ZipRAR.by.CJVFX_0.3.1_Legacy-x64-setup.exe](https://github.com/ceejvfx/ziprar/releases/download/v0.3.1/ZipRAR.by.CJVFX_0.3.1_Legacy-x64-setup.exe) | Legacy installer, 64-bit. Most PCs: 64-bit. |
| Windows 7 / 8 / 8.1 — Legacy | [ZipRAR.by.CJVFX_0.3.1_Legacy-x86-setup.exe](https://github.com/ceejvfx/ziprar/releases/download/v0.3.1/ZipRAR.by.CJVFX_0.3.1_Legacy-x86-setup.exe) | Legacy installer, 32-bit (32-bit PCs only). |
| Windows 7 / 8 / 8.1 — Legacy | [ZipRAR-Legacy-x64-portable.zip](https://github.com/ceejvfx/ziprar/releases/download/v0.3.1/ZipRAR-Legacy-x64-portable.zip) | Legacy portable, 64-bit. |
| Windows 7 / 8 / 8.1 — Legacy | [ZipRAR-Legacy-x86-portable.zip](https://github.com/ceejvfx/ziprar/releases/download/v0.3.1/ZipRAR-Legacy-x86-portable.zip) | Legacy portable, 32-bit. |
| Linux (any distro) | [ZipRAR.by.CJVFX_0.3.1_amd64.AppImage](https://github.com/ceejvfx/ziprar/releases/download/v0.3.1/ZipRAR.by.CJVFX_0.3.1_amd64.AppImage) | `chmod +x` and run. |
| Debian / Ubuntu | [ZipRAR.by.CJVFX_0.3.1_amd64.deb](https://github.com/ceejvfx/ziprar/releases/download/v0.3.1/ZipRAR.by.CJVFX_0.3.1_amd64.deb) | Installs with your package manager. |

## What's new in v0.3.1
- Fixed in-app update failing with "missing required key downloadUrl": the updater now accepts both `downloadUrl` and `download_url` argument spellings on Windows and Linux, so Update now works from previous versions. If you are on v0.2.4 or older and Update now still errors, install this release once over your current copy — settings and archives stay as they are — and in-app updates work from then on.

## What's new in v0.3.0 (previous release)

- **CJVFX board redesign** — AMOLED Purple Dark theme (light theme included, readable, same screen on switch), sidebar navigation: Home, Create Archive, Extract Archive, Game Pack, Dupe Scan, Send-to-Phone, Settings, About, with the stacked-archive home hero: Create. Extract. Manage.
- **Archive View toolbar** — Open, Extract, Add, Test, Delete, More. Every previous command (View, Info/Properties, Convert, Repair, Comment, Search, Checksum, Benchmark, Scheduler, Mount, Defender/ClamAV scan, Export) lives under More; keyboard shortcuts are unchanged.
- **Background progress** — big percentage, estimated time, current file, Pause / Cancel / Run in background.
- **Right-click menu** — Open, Extract Here, Extract to folder, Add to Archive, Scan with Dupe Scan, Send to Phone, Properties (in-app menu; Explorer verbs unchanged).
- All archive functions from v0.2.4 remain, including verified true in-app updates.

## What's new in v0.2.4

- **True in-app updates** — **Update now** downloads the update inside ZipRAR with progress and Cancel, verifies it against the release (size and SHA-256), then starts the installer from the app. No browser is ever opened.
- **Honest update failures** — if a download fails, is interrupted, or does not pass verification, ZipRAR says so plainly and offers **Retry**. Partial or damaged downloads are deleted and never installed.
- **Portable copies update in place** — portable builds download the portable package, apply it over their own folder with a backup of the previous version, and reopen with the new version.
- **Updates never interrupt your work** — the update waits until running archive jobs finish before it starts, and ZipRAR closes itself so the installer can finish cleanly.
- Everything from v0.2.3 remains: update prompt with What's New and **Update now** / **Later**, smooth big archives, right-click "Extract here via ZipRAR", no demo mode, Rar installs with ZipRAR.

## What's new in v0.2.3

- **Update prompt** — ZipRAR now prompts when a newer version is ready, showing What's New with **Update now** and **Later**. Later snoozes until a later day; **Check for updates** in Settings works anytime and says "You're up to date" when current.
- **Update install fix** — the update installer download now starts correctly from the update prompt (it could fail before).
- **Quiet by default** — update checks stay silent when you are offline, and the prompt waits until running jobs finish instead of interrupting them.
- Everything from v0.2.2 remains: smooth big archives, right-click "Extract here via ZipRAR", no demo mode, Rar installs with ZipRAR.

## What's new in v0.2.2

- **Smooth on big archives** — opening, listing, scrolling and selecting stay responsive even with tens of thousands of files: archives open on a background thread, folder sizes are indexed once, the file list renders in chunks as you scroll, and progress updates are throttled so extraction never floods the window.
- **Right-click Extract here via ZipRAR** — setup now registers Explorer verbs for .zip, .rar, .7z, .tar, .gz, .bz2, .xz and .tgz: “Extract here via ZipRAR”, “Extract to folder via ZipRAR”, “Open with ZipRAR”, “Test archive via ZipRAR”, plus “Add to archive via ZipRAR” on files and folders. Multi-select works in one pass; extraction runs in the app window with progress, password prompt and overwrite choices. Toggle anytime in Settings > Integration.
- **No demo mode** — the browser demo preview and its seeded sample data are removed; the app always runs against the real backend. Fixed a shell configuration bug that could leave the window disconnected from the engine (the old demo fallback masked it); settings now save and apply reliably, including the context-menu toggle.
- **Extract-all fix** — “Extract” with the All files scope now extracts every file (an empty selection was previously read as “extract nothing”).
- From v0.2.1: Rar installs with ZipRAR — the Windows installer offers “Also install RARLAB Rar (free trial)” (on by default, easy to untick; silent installs can pass `/NORAR`). Setup downloads the official Rar installer from rarlab.com during setup and runs it, so RAR creation works right away. Rar is RARLAB's product (free 40-day trial, then a licence is required by RARLAB). ZipRAR itself is free and never bundles Rar. Uninstalling ZipRAR never removes Rar.
- **Install Rar now in the app** — portable builds and existing installs get an “Install Rar now” button in the RAR dialog and in Settings > RAR creation; it downloads the official installer from rarlab.com with progress and launches it.
- **Offline-safe** — if the Rar download fails (for example, no connection), ZipRAR still finishes installing and Rar can be added later.
- From v0.2.0: RAR creation (solid, recovery record, split, password), Windows 7/8/8.1 Legacy builds, new logo.

## Highlights

- Open, extract, compress, create, password-protect, split, test, repair and convert **ZIP, RAR, 7z, TAR, TAR.GZ, TGZ, GZ, BZ2, XZ** archives (password-protected and split multi-part archives included)
- **Create RAR archives** using RARLAB's Rar — setup can download it from rarlab.com during install (free trial; ZipRAR never bundles it), and ZipRAR detects `rar.exe` automatically
- **Windows 7 to 11**: standard build for Windows 10/11, Legacy build (64-bit + 32-bit) for Windows 7 SP1, 8 and 8.1
- **Low-space extraction** (the Hatch signature): the ZIP shrinks as it extracts, so a nearly full drive can still open big archives — each file is CRC-verified before the archive is truncated, and any failure stops safely
- Sidebar navigation with an Open / Extract / Add / Test / Delete / More archive toolbar and file table — WinRAR users feel at home immediately
- Modern animated dialogs everywhere; Purple Dark by default, readable light theme, or follow your system
- Game Pack backups with SHA-256 manifest verification
- Duplicate scan with a strict rule: only same name **and** same content counts as a duplicate
- Send to phone over WiFi with a QR code, watch-folder auto-extract, backup scheduler, checksums, benchmark, self-extracting archives, command line
- One-click updates from GitHub Releases (stable + optional beta channel)
- Works fully offline; the network is only used for update checks, Send to phone on your LAN, and the optional Rar download from rarlab.com

## System requirements

- **Standard build:** Windows 10 (1803) or higher, or Windows 11, 64-bit. The WebView2 bootstrapper is included in the installer.
- **Legacy build:** Windows 7 SP1, 8 or 8.1 — 64-bit (`Legacy-x64`) for most PCs, 32-bit (`Legacy-x86`) for 32-bit PCs.
- **Linux:** modern 64-bit distro (AppImage) or Debian/Ubuntu (.deb).
- **RAR creation (optional):** RARLAB's Rar installed on your PC (`rar.exe`). ZipRAR never bundles it; everything else works without it.

## Platform differences

| Feature | Windows (7–11) | Linux |
|---|---|---|
| Explorer context menu | Registry menu (Win11: under "Show more options"; Win10: main menu) | Nautilus scripts + Dolphin service menus |
| File associations | Opt-in in Settings | Shipped in the .desktop entry |
| Taskbar progress | Yes | Gracefully skipped |
| Antivirus scan hook | Windows Defender (MpCmdRun) | ClamAV if installed |
| Backup scheduler | Windows Task Scheduler | systemd user timers |
| Mount as folder | Temp-folder view opened in Explorer (true WinFsp mount is staged) | Temp-folder view opened in file manager |
| RAR creation | Yes — uses your RARLAB Rar (`rar.exe`), never bundled | Needs RARLAB's Rar installed |

## Command line

```
archiver extract <archive> [dest] [--password pw] [--low-space]
archiver create <out.zip|out.7z|out.rar> <files...> [--level 0-9] [--password pw]
archiver test <archive>
archiver list <archive>
archiver --version
```

Creating `.rar` needs RARLAB's Rar on your PC (see System requirements).

## Build from source

```
cargo test -p archiver-engine
cargo build -p sfx-stub --release
cp target/release/sfx-stub* src-tauri/stub/
tauri build
```

## Download stats

Every download is counted automatically by GitHub (each release file has an official `download_count`). A daily GitHub Actions job records the totals into this repo — no manual tracking:

- Live counter + growth chart: https://ceejvfx.github.io/ziprar/#stats
- Daily history: [stats/downloads.csv](stats/downloads.csv)
- Current totals (machine-readable): [stats/downloads.json](stats/downloads.json)

The app's About screen shows the same live total.

## License

MIT. Made by Carl Justine Dagohoy (CJVFX).
