#!/usr/bin/env bash
# Ping IndexNow (Bing, Yandex, and other participating engines) that
# ZipRAR's pages changed. The key file must be live at:
# https://ceejvfx.github.io/ziprar/00e015dac2f34d47a412a624794606df.txt
set -euo pipefail

KEY="00e015dac2f34d47a412a624794606df"
HOST="ceejvfx.github.io"

curl -sS -X POST "https://api.indexnow.org/indexnow" \
  -H "Content-Type: application/json; charset=utf-8" \
  -d @- <<JSON
{
  "host": "$HOST",
  "key": "$KEY",
  "keyLocation": "https://$HOST/ziprar/$KEY.txt",
  "urlList": [
    "https://ceejvfx.github.io/ziprar/",
    "https://ceejvfx.github.io/ziprar/guides/extract-rar-free.html",
    "https://ceejvfx.github.io/ziprar/guides/winrar-alternative.html",
    "https://ceejvfx.github.io/ziprar/guides/low-disk-space.html",
    "https://ceejvfx.github.io/ziprar/guides/extract-zip-7z-tar.html",
    "https://ceejvfx.github.io/ziprar/guides/password-split-repair-archives.html",
    "https://ceejvfx.github.io/ziprar/guides/ziprar-vs-winrar-vs-7zip.html",
    "https://ceejvfx.github.io/ziprar/guides/password-protect-zip.html",
    "https://ceejvfx.github.io/ziprar/guides/open-7z-file-windows.html"
  ]
}
JSON

echo
echo "IndexNow ping sent. HTTP 200/202 = accepted."
