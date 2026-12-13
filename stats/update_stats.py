#!/usr/bin/env python3
"""Record ZipRAR download counts from the GitHub Releases API.

GitHub automatically increments download_count on every release-asset
download. This script snapshots those counters into:
  stats/downloads.csv   one row per day (date,total,windows,linux,latest_version,latest_count)
  stats/downloads.json  current totals + full history + direct asset URLs
Run daily by .github/workflows/stats.yml; no manual steps.
"""
import csv
import json
import os
import sys
import urllib.request
from datetime import datetime, timezone

REPO = "ceejvfx/ziprar"
HERE = os.path.dirname(os.path.abspath(__file__))
CSV_PATH = os.path.join(HERE, "downloads.csv")
JSON_PATH = os.path.join(HERE, "downloads.json")


def fetch_releases():
    req = urllib.request.Request(
        f"https://api.github.com/repos/{REPO}/releases?per_page=100",
        headers={"Accept": "application/vnd.github+json", "User-Agent": "ziprar-stats"},
    )
    token = os.environ.get("GITHUB_TOKEN")
    if token:
        req.add_header("Authorization", f"Bearer {token}")
    with urllib.request.urlopen(req, timeout=30) as resp:
        return json.loads(resp.read().decode("utf-8"))


def kind_of(name):
    n = name.lower()
    # Legacy (Windows 7/8) assets first so they are never misfiled
    # as the standard Windows build.
    if n.endswith("legacy-x64-setup.exe"):
        return "legacy-setup-exe-x64"
    if n.endswith("legacy-x86-setup.exe"):
        return "legacy-setup-exe-x86"
    if "legacy-x64" in n and "portable" in n and n.endswith(".zip"):
        return "legacy-portable-x64"
    if "legacy-x86" in n and "portable" in n and n.endswith(".zip"):
        return "legacy-portable-x86"
    if n.endswith("setup.exe"):
        return "setup-exe"
    if "portable" in n and n.endswith(".zip"):
        return "portable-zip"
    if n.endswith(".appimage"):
        return "appimage"
    if n.endswith(".deb"):
        return "deb"
    return None


def main():
    releases = [r for r in fetch_releases() if not r.get("draft")]
    total = windows = linux = 0
    per_version = []
    assets = {}
    for rel in releases:
        rw = rl = rt = 0
        for a in rel.get("assets", []):
            c = a.get("download_count", 0)
            n = a.get("name", "").lower()
            rt += c
            if n.endswith(".exe") or "portable" in n:
                rw += c
            elif n.endswith(".appimage") or n.endswith(".deb"):
                rl += c
            k = kind_of(a.get("name", ""))
            if k and k not in assets:
                assets[k] = {"url": a.get("browser_download_url", ""), "count": c, "name": a.get("name", "")}
        total += rt
        windows += rw
        linux += rl
        per_version.append({
            "version": rel.get("tag_name", ""),
            "date": (rel.get("published_at") or "")[:10],
            "windows": rw, "linux": rl, "total": rt,
        })
    latest = per_version[0] if per_version else {"version": "", "total": 0}
    today = datetime.now(timezone.utc).strftime("%Y-%m-%d")

    rows = []
    if os.path.exists(CSV_PATH):
        with open(CSV_PATH, newline="") as f:
            rows = [r for r in csv.DictReader(f) if r.get("date") and r["date"] != today]
    rows.append({
        "date": today, "total": total, "windows": windows, "linux": linux,
        "latest_version": latest["version"], "latest_count": latest["total"],
    })
    rows.sort(key=lambda r: r["date"])
    with open(CSV_PATH, "w", newline="") as f:
        w = csv.DictWriter(f, fieldnames=["date", "total", "windows", "linux", "latest_version", "latest_count"])
        w.writeheader()
        w.writerows(rows)

    history = [{
        "date": r["date"], "total": int(r["total"]),
        "windows": int(r["windows"]), "linux": int(r["linux"]),
    } for r in rows]
    out = {
        "updated": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "total": total, "windows": windows, "linux": linux,
        "latest": {"version": latest["version"], "count": latest["total"]},
        "perVersion": per_version,
        "assets": assets,
        "history": history,
    }
    with open(JSON_PATH, "w") as f:
        json.dump(out, f, indent=2)
    print(f"{today}: total={total} windows={windows} linux={linux} latest={latest['version']} ({latest['total']})")


if __name__ == "__main__":
    sys.exit(main())
