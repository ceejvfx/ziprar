# Microsoft Store — later-step note (deferred)

**Status: deferred on purpose.** The Store is a strong discovery channel for Windows apps, but it has a cost and a packaging step. Do it after v0.1.0 proves stable and the winget listing is live.

## What it takes

1. **Developer account:** one-time registration fee of **$19 USD for individuals** (companies pay more) at https://partner.microsoft.com/dashboard → Apps and games → register. Identity verification (ID check) is part of registration.
2. **MSIX packaging:** the Store accepts MSIX packages (and, for unpackaged Win32, an MSI/EXE with silent-install support via the newer Store submission path). ZipRAR's Tauri NSIS installer can be:
   - wrapped into MSIX with the free **MSIX Packaging Tool** (Microsoft Store app) — record the NSIS install, capture, done; or
   - built as MSIX directly in CI later.
   The NSIS `/S` silent switch already satisfies the silent-install requirement for the EXE path.
3. **Submission:** reserve the name "ZipRAR" (check availability early — names are first-come), fill the listing (reuse `softonic-filehippo.md` texts + screenshots), set price Free, category Utilities & tools, age rating questionnaire, privacy policy URL (a short page on the GitHub Pages site stating "no data collected; network only for updates" suffices — add it when submitting).
4. **Certification:** Microsoft reviews the package (usually 1–3 days). Common rejection causes: installer not silent, app crashes on launch in their test VM, missing privacy policy. Our offline-first design and bundled WebView2 bootstrapper help here.

## Why deferred
- $19 one-time cost — fine later, unnecessary for launch.
- Certification rounds take time; better spent after real-world feedback on v0.1.0.
- winget + GitHub Pages + software directories cover launch discovery without it.

## When to revisit
After: v0.1.0 is public, winget PR merged, and at least one update cycle (v0.2.0) has shipped cleanly. Then reserve the Store name and submit.
