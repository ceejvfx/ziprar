# ZipRAR — winget submission pack

Once ZipRAR is in winget, anyone can install it with:

```
winget install CJVFX.ZipRAR
```

## Files in this folder

| File | Purpose |
|---|---|
| `CJVFX.ZipRAR.yaml` | Version manifest |
| `CJVFX.ZipRAR.installer.yaml` | Installer manifest (URL + SHA256) |
| `CJVFX.ZipRAR.locale.en-US.yaml` | English listing text |

## Before you submit (after the v0.2.1 GitHub Release exists)

1. **Confirm the installer asset name** on https://github.com/ceejvfx/ziprar/releases/tag/v0.2.1 — the standard Windows 10/11 asset is `ZipRAR.by.CJVFX_0.2.1_x64-setup.exe`. If the real name differs, fix `InstallerUrl` in `CJVFX.ZipRAR.installer.yaml`. (winget ships the standard build only; the Legacy Windows 7/8/8.1 builds stay on GitHub Releases.)
2. **Fill in the real SHA256** (replaces the `REPLACE_WITH_SHA256` placeholder in `CJVFX.ZipRAR.installer.yaml`):
   - PowerShell: `Get-FileHash .\ZipRAR.by.CJVFX_0.2.1_x64-setup.exe -Algorithm SHA256`
   - Linux: `sha256sum ZipRAR.by.CJVFX_0.2.1_x64-setup.exe`
3. **Validate locally** (optional but recommended): install winget on a Windows machine and run `winget validate --manifest <folder>` or `winget install --manifest <folder>` to test the manifests before the PR.

## PR steps for microsoft/winget-pkgs

1. Fork https://github.com/microsoft/winget-pkgs on GitHub.
2. Clone your fork. Create the folder path:
   `manifests/c/CJVFX/ZipRAR/0.2.1/`
3. Copy the three YAML files from this folder into it.
4. Commit with a message like `CJVFX.ZipRAR version 0.2.1` and push to your fork.
5. Open a pull request against `microsoft/winget-pkgs` (master). Fill in the PR template checklist.
6. Automated validation runs on the PR (manifest schema, installer download + hash check, install test in a sandbox). Fix anything it flags by pushing to the same branch.
7. A moderator reviews and merges. After merge, `winget install CJVFX.ZipRAR` works for everyone (source refresh can take a few hours).

## Updating for future versions

For each new release (e.g. 0.3.0): copy the folder to `manifests/c/CJVFX/ZipRAR/0.3.0/`, bump `PackageVersion` in all three files, update `InstallerUrl` + `InstallerSha256` + release-notes links, and open a new PR the same way. Tools like `wingetcreate` (https://github.com/microsoft/winget-create) can automate this: `wingetcreate update CJVFX.ZipRAR --urls <installer-url> --version 0.3.0 --submit`.

## Notes
- `InstallerType: nullsoft` matches Tauri's NSIS installer; `Scope: machine` matches the per-machine install mode; silent switch `/S` is the NSIS standard.
- This package is the standard build: minimum Windows 10 (1803) comes from WebView2 — the installer bundles the bootstrapper. Windows 7/8/8.1 users get the Legacy build from GitHub Releases (winget itself needs Windows 10+).
- Do NOT submit before the v0.2.1 release asset is actually downloadable — validation downloads the installer and will fail on a 404.
