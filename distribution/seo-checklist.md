# ZipRAR — SEO & discoverability checklist

Site: https://ceejvfx.github.io/ziprar/ · Repo: https://github.com/ceejvfx/ziprar

## Done ✅

### On-page SEO (all 4 pages)
- [x] Keyword-aware `<title>` and ~155-char meta description per page
- [x] Canonical URL per page; `index, follow` robots meta
- [x] Open Graph + Twitter cards with screenshot image
- [x] JSON-LD: SoftwareApplication (price 0, Windows 7/8/8.1/10/11 + Linux, RAR creation via RARLAB's Rar, UtilitiesApplication, downloadUrl) + FAQPage on home; HowTo + Article + BreadcrumbList on guides — all validated as parseable JSON
- [x] Semantic heading structure (single h1 → h2 → h3), descriptive alt text on every image
- [x] Internal linking: home ↔ 3 guides ↔ each other; breadcrumbs on guides
- [x] Mobile-friendly viewport, responsive layout, fast static HTML/CSS (no frameworks, no build step)
- [x] Content is real static text — fully crawlable with JavaScript off; download buttons are plain links (JS only enhances them)

### Crawlability / engines
- [x] `robots.txt` explicitly allows Googlebot, Bingbot, DuckDuckBot, YandexBot, Bravebot, Applebot
- [x] `sitemap.xml` lists every page, referenced from robots.txt
- [x] Verification placeholders in place: Google + Bing + Yandex meta tags, `BingSiteAuth.xml`
- [x] IndexNow: key file published, GitHub Actions auto-ping on `docs/**` pushes, manual `indexnow-ping.sh`
- [x] English only → no hreflang needed

### Distribution pack prepared
- [x] winget manifests (CJVFX.ZipRAR) + PR instructions
- [x] AlternativeTo listing draft
- [x] Softonic/FileHippo submission texts
- [x] SourceForge mirror note, Microsoft Store later-step note
- [x] Reddit launch-post drafts (`launch-posts.md`)

## Needs Carl 👆
- [ ] Push `docs/` + enable GitHub Pages (Settings → Pages → Deploy from branch → `main` / `/docs`) if not already on
- [ ] Google Search Console: verify + submit sitemap (`SEARCH-CONSOLE.md`)
- [ ] Bing Webmaster Tools: verify + submit sitemap (`SEARCH-ENGINES.md`)
- [ ] Yandex Webmaster: verify + submit sitemap
- [ ] After v0.2.0 release: update winget PR #505534 manifests to v0.2.0 + new SHA256 (or open a new version PR if merged)
- [ ] Submit AlternativeTo listing; Softonic/FileHippo forms
- [ ] Add backlinks (below)

## Realistic expectations 🎯
- The bare query **"rar"** belongs to RARLAB/WinRAR and big download portals — nobody new wins it, and that's fine.
- **Win long-tail first.** Target queries where a helpful page can rank within weeks–months:
  - "free rar extractor" → `guides/extract-rar-free.html`
  - "winrar alternative" / "best free winrar alternative" → `guides/winrar-alternative.html`
  - "extract zip low disk space" / "not enough space to unzip" → `guides/low-disk-space.html` (almost no competition — this is ZipRAR's unique angle)
  - "open 7z file" → home + extract guide
- Brand query "ziprar" should rank #1 quickly once indexed (the name is unique).
- Timeline: indexing in days, first long-tail rankings in ~4–12 weeks, growing with backlinks and updates. SEO is a slow compounding channel; directories (winget, AlternativeTo) and community posts give the early users.

## Next steps / backlinks 🔗
1. **Portfolio:** add ZipRAR to https://portfolio-cjd.netlify.app/ projects with a link to the site (your strongest owned backlink).
2. **GitHub profile:** pin the ziprar repo on github.com/ceejvfx; add the site URL to the repo's About → Website field.
3. **CJ Hub:** list ZipRAR in the CJ Hub catalogue alongside your Android apps.
4. **Directories:** winget (biggest), AlternativeTo (add under WinRAR/7-Zip/PeaZip pages too), Softonic, FileHippo, SourceForge mirror.
5. **Community:** post the launch drafts in `launch-posts.md` (r/software, r/Windows11) — honest, no spam; answer comments.
6. **Content later:** add a guide per release-worthy feature (e.g. "how to password-protect a ZIP", "open 7z files on Windows 11") — each new guide is a new long-tail entry point. Update sitemap + IndexNow list when adding pages.
7. **Keep fresh:** bump `lastmod` in sitemap.xml when pages change; the IndexNow workflow pings automatically on push.
