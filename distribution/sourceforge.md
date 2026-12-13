# SourceForge mirror — setup note (optional)

**Why optional:** GitHub Releases is ZipRAR's primary home and is enough for the website, winget, and updates. A SourceForge project adds a second discovery surface (SourceForge still ranks well in search for "download <tool>" queries and has its own software directory), but it also means uploading every release twice. Recommendation: do it once v0.1.0 is stable, and keep it as a mirror only.

## Project creation steps

1. Create a free account at https://sourceforge.net (or sign in).
2. **Create Project** → name: `ZipRAR` → UNIX name (URL): `ziprar` (if taken, try `ziprar-cjvfx`).
3. Project summary: paste the short description from `softonic-filehippo.md`.
4. Set the project homepage to https://ceejvfx.github.io/ziprar/ and link the GitHub repo as the code repository (SourceForge lets you point to an external repo instead of hosting code there).
5. License: MIT. Category: Utilities → Archiving / Compression. Operating systems: Windows, Linux.
6. Upload screenshots (`docs/images/*.webp` → convert to PNG if needed).

## File release mirroring (per version)

1. In the project: **Files → Add Folder** → name it `0.1.0`.
2. Upload the same 4 assets as the GitHub release: Windows installer (.exe), Windows portable (.zip), Linux AppImage, Linux .deb.
3. Set the Windows installer as the **default download for Windows** and the AppImage/.deb for Linux (Files → click the "i" / default-download settings per file).
4. Add a short README/notes file pointing to the GitHub release notes.

## Keep in sync
- Every GitHub release → mirror the same files to SourceForge within a day or two, so searchers never land on a stale version.
- Never make SourceForge the only source of a build — GitHub stays canonical (the in-app updater reads GitHub Releases).
