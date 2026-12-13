# ZipRAR — launch post drafts (Reddit)

Honest, no-hype drafts. Post from your own account, disclose that you're the developer (both subs require/appreciate it), and stick around to answer comments. Post r/software first; r/Windows11 a few days later (don't cross-post the same text the same day).

---

## r/software

**Title:** I built ZipRAR — a free, open-source archiver with a WinRAR-style layout, modern Windows 11 design, and extraction that works on nearly full disks

**Body:**

Hi r/software — I'm Carl, a student developer from the Philippines. I got tired of WinRAR's trial nags and 7-Zip's dated UI, so I built my own archiver: **ZipRAR** (free, MIT open source, Windows 7, 8, 10, 11 and Linux).

What it does:
- Opens/extracts/creates/tests ZIP, RAR, 7z, TAR, GZ, BZ2, XZ (RAR creation uses RARLAB's Rar on your PC — ZipRAR never bundles it, it detects rar.exe)
- **Low-space extraction:** the ZIP shrinks as it extracts. Each file is CRC-verified before its data is removed from the archive, and any failure stops safely — so a nearly full drive can open big archives that fail elsewhere. This came from my Android app Hatch, built for low-storage phones.
- Familiar WinRAR layout (Add / Extract To / Test / View / Delete, right-click "Extract Here") with a modern Fluent design, light/dark themes
- Extras: game backup packs with SHA-256 verification, a duplicate scan (only same name + same content counts), send-to-phone over WiFi via QR, backup scheduler, one-click updates
- Windows 7/8/8.1 Legacy build (64-bit and 32-bit) alongside the standard Windows 10/11 build
- Works fully offline; no ads, no account, no nags

Honest limitations: RAR creation needs RARLAB's Rar installed (ZipRAR never bundles it), Windows 7/8/8.1 use a separate Legacy download, it's v0.2.0 so expect rough edges, and 7-Zip still compresses 7z files better than anyone.

Site + download: https://ceejvfx.github.io/ziprar/ — source: https://github.com/ceejvfx/ziprar

I'd genuinely appreciate feedback and bug reports. Happy to answer questions about how low-space mode works.

---

## r/Windows11

**Title:** ZipRAR — a free archiver that actually looks like a Windows 11 app (Fluent design, dark mode, no trial nags)

**Body:**

One thing that always bugged me on Windows 11: the best archivers still look like Windows 7 apps. So I built **ZipRAR** — a free, open-source archiver with a proper Fluent design: Mica-friendly surfaces, rounded modern dialogs, light/dark themes that follow your system, and a layout WinRAR users will recognize instantly (Add / Extract To / Test / View / Delete, right-click Extract Here).

It handles ZIP, RAR, 7z, TAR, GZ, BZ2 and XZ — including creating RAR archives when RARLAB's Rar is installed (ZipRAR never bundles it). My favorite feature: **low-space extraction** — the ZIP shrinks as it extracts (CRC-verified per file), so you can unzip a big game backup even when your SSD is nearly full.

Also included: Explorer context menu, taskbar progress, game backup packs, duplicate scan, send-to-phone via QR, and one-click updates. Windows 10 (1803)+ and Linux, with a Legacy build for Windows 7/8/8.1 PCs too. Completely free, MIT licensed, works offline.

Download: https://ceejvfx.github.io/ziprar/ · GitHub: https://github.com/ceejvfx/ziprar

I'm the developer — feedback and bug reports very welcome.

---

## Posting checklist
- [ ] v0.2.0 release is live and download links work (test in a private window)
- [ ] Site is live at https://ceejvfx.github.io/ziprar/
- [ ] Screenshots attached to the post (use docs/images/)
- [ ] Reply to comments within the first hours; fix reported bugs fast and say so in-thread
- [ ] Don't repost if removed — read the sub rules and ask mods first
