# Google Search Console — ZipRAR setup

Site: **https://ceejvfx.github.io/ziprar/**

Full all-engines guide (Google, Bing, Yandex, Brave/DuckDuckGo, IndexNow): see `SEARCH-ENGINES.md` in this folder. This file is the Google-only quick version.

## Steps (about 5 minutes)

1. Go to https://search.google.com/search-console and sign in with the same account you use for your portfolio property.
2. Property dropdown (top-left) → **Add property** → **URL prefix** → enter `https://ceejvfx.github.io/ziprar/` → Continue.
3. Pick the **HTML tag** verification method.
4. Copy the value inside `content="..."` from the tag Google shows you.
5. Open `docs/index.html`, find `REPLACE_WITH_GOOGLE_VERIFICATION_CODE`, and replace it with that value. Commit + push. Wait ~1 minute for GitHub Pages to deploy.
6. Back in Search Console, click **Verify**. (If it fails, wait another minute and retry — Pages deploys can lag slightly.)
7. Left menu → **Sitemaps** → enter `sitemap.xml` → **Submit**.
8. Optional: **URL Inspection** → paste each of the 4 page URLs → **Request indexing**, to speed up first indexing.

## Notes
- Keep the verification meta tag in `index.html` permanently — Google re-checks it.
- Indexing is not instant: first appearance in Google results typically takes a few days to a few weeks for a brand-new site. Long-tail searches ("free rar extractor", "winrar alternative") are the realistic early wins — see `seo-checklist.md`.
- Bing/Yandex verification and IndexNow are covered in `SEARCH-ENGINES.md`.
