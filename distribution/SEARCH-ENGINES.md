# ZipRAR — Search Engine Submission Guide (all engines)

Site: **https://ceejvfx.github.io/ziprar/** (GitHub Pages, served from the `main` branch `/docs` folder)

## Already done for you ✅

- Full SEO on every page: titles, meta descriptions, canonical URLs, Open Graph/Twitter cards, JSON-LD (SoftwareApplication, FAQ, HowTo, Article, Breadcrumbs)
- `docs/robots.txt` — explicitly allows Googlebot, Bingbot, DuckDuckBot, YandexBot, Bravebot, Applebot + everyone else
- `docs/sitemap.xml` — lists all 4 pages
- Verification placeholders ready in `docs/index.html` (Google, Bing, Yandex meta tags) and `docs/BingSiteAuth.xml`
- IndexNow key file published: `docs/00e015dac2f34d47a412a624794606df.txt` (key: `00e015dac2f34d47a412a624794606df`)
- IndexNow auto-ping: GitHub Actions workflow (`.github/workflows/indexnow.yml`) + manual script (`distribution/indexnow-ping.sh`)
- Static HTML with real text content — every page is fully crawlable with JavaScript off; download buttons are plain links

## What only you can do 👆 (needs your account clicks)

### 1. Google Search Console (~5 min)
You already have Search Console for your portfolio — this is just a second property.

1. Go to https://search.google.com/search-console and sign in.
2. Click the property dropdown (top-left) → **Add property**.
3. Choose **URL prefix**, enter `https://ceejvfx.github.io/ziprar/` → Continue.
4. Choose the **HTML tag** verification method. Google shows a tag like `<meta name="google-site-verification" content="abc123...">`.
5. Copy only the `content="..."` value. In `docs/index.html`, replace `REPLACE_WITH_GOOGLE_VERIFICATION_CODE` with it. Commit and push; wait ~1 minute for Pages to deploy.
6. Back in Search Console, click **Verify**.
7. In the left menu: **Sitemaps** → enter `sitemap.xml` → Submit.
8. Optional but helpful: **URL Inspection** → paste the homepage URL → **Request indexing**. Repeat for the 3 guide pages.

### 2. Bing Webmaster Tools (~5 min) — also covers Yahoo, Ecosia, and feeds DuckDuckGo/Brave
Bing's index powers Yahoo Search, Ecosia, and partly DuckDuckGo and Brave — one verification here covers most non-Google engines.

1. Go to https://www.bing.com/webmasters and sign in (Microsoft account).
2. **Add a site** → enter `https://ceejvfx.github.io/ziprar/`. (Bing may offer to import from Google Search Console — that also works and skips manual verification.)
3. Verify one of these ways:
   - **Meta tag:** copy the `content` value of the `msvalidate.01` tag → replace `REPLACE_WITH_BING_VERIFICATION_CODE` in `docs/index.html` → push → click Verify.
   - **XML file:** Bing offers a `BingSiteAuth.xml` download → overwrite `docs/BingSiteAuth.xml` with it → push → click Verify.
4. After verification: **Sitemaps** (left menu) → Submit sitemap → `https://ceejvfx.github.io/ziprar/sitemap.xml`.
5. IndexNow: nothing to set up here — Bing accepts IndexNow pings automatically once the key file is live (it is, after you push). The GitHub Actions workflow pings on every site update. In Bing Webmaster Tools you can watch it under **IndexNow** in the left menu.

### 3. Yandex Webmaster (~5 min)
1. Go to https://webmaster.yandex.com and sign in (create a free Yandex account if needed).
2. **Add site** → `https://ceejvfx.github.io/ziprar/`.
3. Choose **Meta tag** verification → copy the `content` value → replace `REPLACE_WITH_YANDEX_VERIFICATION_CODE` in `docs/index.html` → push → click Check.
4. Go to **Indexing → Sitemap files** → add `https://ceejvfx.github.io/ziprar/sitemap.xml`.

### 4. Brave Search & DuckDuckGo — nothing to submit ✅
- DuckDuckGo and Brave build much of their index from Bing's index plus their own crawlers. Your `robots.txt` explicitly allows DuckDuckBot and Bravebot, and Bing verification + sitemap (step 2) gets you into their pipeline.
- Brave's own webmaster program is invite-only — there is no public submission form. Being crawlable + in Bing's index is the correct and complete setup.

### Not doing: Baidu
Baidu effectively requires a Chinese web presence (ICP filing, Chinese-language site) to index meaningfully. For an English-language GitHub Pages site it returns nothing — skipped on purpose.

## IndexNow — how it works here
IndexNow tells Bing/Yandex (and other participating engines) "these URLs changed" instantly instead of waiting for the next crawl.

- Key: `00e015dac2f34d47a412a624794606df` — published at https://ceejvfx.github.io/ziprar/00e015dac2f34d47a412a624794606df.txt (this file proves you own the key)
- Automatic: `.github/workflows/indexnow.yml` runs on every push to `main` that touches `docs/**` and pings all 4 sitemap URLs
- Manual: run `bash distribution/indexnow-ping.sh` anytime
- Note: Google does not use IndexNow (Google uses Search Console + sitemap). IndexNow covers Bing, Yandex, and other participating engines.

## One simple checklist

| Engine | Verify | Submit sitemap | Status |
|---|---|---|---|
| Google | 👆 Paste meta code in `docs/index.html`, click Verify | 👆 Search Console → Sitemaps → `sitemap.xml` | Needs your click |
| Bing (+Yahoo/Ecosia) | 👆 Meta tag or BingSiteAuth.xml, click Verify | 👆 Bing Webmaster → Sitemaps | Needs your click |
| Bing IndexNow | ✅ Done (key file + workflow) | ✅ Auto on every push | Done by us |
| Yandex | 👆 Paste meta code, click Check | 👆 Indexing → Sitemap files | Needs your click |
| DuckDuckGo | ✅ Nothing to submit (Bing index + robots allow) | ✅ Covered by Bing sitemap | Done by us |
| Brave | ✅ Nothing to submit (invite-only; Bing index + robots allow) | ✅ Covered by Bing sitemap | Done by us |
| Baidu | — skipped (needs ICP/Chinese presence) | — | Intentional |

**Order of operations:** push the site first (so Pages is live and the key file resolves), then do Google → Bing → Yandex. After the first push, run `bash distribution/indexnow-ping.sh` once to announce the launch.
