# ZipRAR by CJVFX

A modern, lightweight archiver for **Windows 10+** and **Linux** — Carl Justine Dagohoy's own take on the classic archiver: familiar WinRAR-style layout, a Windows 11 Fluent design, and features the classics don't have.

## Download

From the [Releases](https://github.com/ceejvfx/ziprar/releases) page:

- **Windows installer (.exe)** — recommended. Needs Windows 10 (1803) or higher; the WebView2 bootstrapper is included. Windows 7/8 are not supported.
- **Windows portable (.zip)** — no install; settings stay beside the exe.
- **Linux AppImage** — `chmod +x` and run.
- **Linux .deb** — Debian/Ubuntu package.

## Highlights

- Open, extract, create, test, repair and convert **ZIP, RAR, 7z, TAR, GZ, BZ2, XZ** (RAR is extract/test only — creating RAR is proprietary)
- **Low-space extraction** (the Hatch signature): the ZIP shrinks as it extracts, so a nearly full drive can still open big archives — each file is CRC-verified before the archive is truncated, and any failure stops safely
- Familiar layout: menu bar, Add / Extract To / Test / View / Delete toolbar, file table, right-click "Extract Here" — WinRAR users feel at home immediately
- Modern dialogs everywhere, light/dark themes that follow your system
- Game Pack backups with SHA-256 manifest verification
- Duplicate scan with a strict rule: only same name **and** same content counts as a duplicate
- Send to phone over WiFi with a QR code, watch-folder auto-extract, backup scheduler, checksums, benchmark, self-extracting archives, command line
- One-click updates from GitHub Releases (stable + optional beta channel)
- Works fully offline; the network is only used for update checks and Send to phone on your LAN

## Platform differences

| Feature | Windows 10+ | Linux |
|---|---|---|
| Explorer context menu | Registry menu (Win11: under "Show more options"; Win10: main menu) | Nautilus scripts + Dolphin service menus |
| File associations | Opt-in in Settings | Shipped in the .desktop entry |
| Taskbar progress | Yes | Gracefully skipped |
| Antivirus scan hook | Windows Defender (MpCmdRun) | ClamAV if installed |
| Backup scheduler | Windows Task Scheduler | systemd user timers |
| Mount as folder | Temp-folder view opened in Explorer (true WinFsp mount is staged) | Temp-folder view opened in file manager |

## Command line

```
archiver extract <archive> [dest] [--password pw] [--low-space]
archiver create <out.zip|out.7z> <files...> [--level 0-9] [--password pw]
archiver test <archive>
archiver list <archive>
archiver --version
```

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
