"use strict";
/* =====================================================================
   ZipRAR by CJVFX — frontend (vanilla JS, no build step)
   The Tauri 2 shell loads this file. All backend calls go through
   call() which guards invoke access.
   ===================================================================== */

/* ---------------- Tauri bridge ---------------- */
const TAURI = window.__TAURI__ || null;
const invokeFn = (TAURI ? (TAURI.core?.invoke || TAURI.invoke || null) : null)
  || window.__TAURI_INTERNALS__?.invoke || null;
const listenFn = TAURI ? (TAURI.event?.listen || null) : null;

/* call(cmd, args): invoke a shell command. ZipRAR runs inside its
   Tauri shell; without the shell bridge there is no backend. */
async function call(cmd, args) {
  if (!invokeFn) throw new Error("ZipRAR backend unavailable: " + cmd);
  return invokeFn(cmd, args || {});
}
function openExternal(url) {
  if (TAURI?.opener?.openUrl) { TAURI.opener.openUrl(url); return; }
  window.open(url, "_blank");
}
const APP_VERSION_FALLBACK = "0.3.1";
let cachedAppVersion = APP_VERSION_FALLBACK;
async function getAppVersion() {
  try {
    const v = await call("app_version", {});
    if (v) cachedAppVersion = String(v);
  } catch (e) { /* keep fallback */ }
  return cachedAppVersion;
}
function fillAppVersion(el, prefix) {
  if (!el) return;
  el.textContent = (prefix || "") + cachedAppVersion;
  getAppVersion().then((v) => { if (el.isConnected) el.textContent = (prefix || "") + v; });
}
function onEvent(name, handler) {
  if (listenFn) listenFn(name, (e) => handler(e.payload));
}

/* ---------------- Helpers ---------------- */
const $ = (s, r) => (r || document).querySelector(s);
const $$ = (s, r) => Array.from((r || document).querySelectorAll(s));
const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const ARCHIVE_EXTS = [".zip", ".7z", ".rar", ".tar", ".gz", ".tgz", ".xz", ".bz2", ".zst", ".iso", ".cab"];
const isArchivePath = (p) => ARCHIVE_EXTS.some((e) => String(p).toLowerCase().endsWith(e));
const baseName = (p) => String(p).replace(/[\\/]+$/, "").split(/[\\/]/).pop() || p;
const dirName = (p) => { const s = String(p).replace(/[\\/]+$/, ""); const i = Math.max(s.lastIndexOf("/"), s.lastIndexOf("\\")); return i > 0 ? s.slice(0, i) : s; };
const todayStamp = () => { const d = new Date(); return d.getFullYear() + "-" + String(d.getMonth() + 1).padStart(2, "0") + "-" + String(d.getDate()).padStart(2, "0"); };

function fmtSize(n) {
  if (n == null || isNaN(n)) return "—";
  if (n < 1024) return n + " B";
  const units = ["KB", "MB", "GB", "TB"];
  let v = n / 1024, i = 0;
  while (v >= 1024 && i < units.length - 1) { v /= 1024; i++; }
  return (v >= 100 ? v.toFixed(0) : v.toFixed(1)) + " " + units[i];
}
function fmtDate(iso) {
  if (!iso) return "—";
  const d = new Date(iso);
  if (isNaN(d)) return String(iso);
  return d.toLocaleDateString(undefined, { year: "numeric", month: "short", day: "numeric" }) + " " +
         d.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });
}
function fmtEta(sec) {
  if (!isFinite(sec) || sec < 0) return "—";
  if (sec < 60) return Math.ceil(sec) + "s";
  if (sec < 3600) return Math.floor(sec / 60) + "m " + Math.ceil(sec % 60) + "s";
  return Math.floor(sec / 3600) + "h " + Math.floor((sec % 3600) / 60) + "m";
}
function extOf(name) { const i = String(name).lastIndexOf("."); return i > 0 ? String(name).slice(i + 1).toLowerCase() : ""; }
function typeOf(entry) {
  if (entry.is_dir) return "Folder";
  const e = extOf(entry.path);
  const map = {
    txt: "Text", md: "Text", log: "Text", json: "JSON", xml: "XML", ini: "Config", cfg: "Config",
    jpg: "Image", jpeg: "Image", png: "Image", gif: "Image", webp: "Image", bmp: "Image", svg: "Image",
    mp4: "Video", mkv: "Video", webm: "Video", avi: "Video", mov: "Video",
    mp3: "Audio", wav: "Audio", ogg: "Audio", flac: "Audio",
    exe: "Program", dll: "Library", msi: "Installer", apk: "Android app",
    pdf: "PDF", doc: "Document", docx: "Document", xls: "Spreadsheet", xlsx: "Spreadsheet",
    js: "Script", ts: "Script", php: "Script", py: "Script", html: "Web page", css: "Stylesheet",
    sav: "Save file", dat: "Data", bin: "Data", zip: "Archive", "7z": "Archive", rar: "Archive",
  };
  return map[e] || (e ? e.toUpperCase() + " file" : "File");
}
function iconFor(entry) {
  if (entry.is_dir) return "i-folder";
  const t = typeOf(entry);
  if (t === "Image") return "i-image";
  if (t === "Text" || t === "Document" || t === "PDF") return "i-text";
  if (t === "Video") return "i-media";
  if (t === "Audio") return "i-audio";
  if (t === "Script" || t === "Web page" || t === "Stylesheet" || t === "JSON" || t === "XML") return "i-code";
  if (t === "Archive") return "i-archive";
  return "i-file";
}
function iconSvg(name, cls) { return `<svg class="ic ${cls || ""}"><use href="#${name}"/></svg>`; }

/* ---------------- State ---------------- */
const DEFAULT_SETTINGS = {
  theme: "dark",            // dark (Purple Dark, board default) | light | auto
  view: "table",            // table | grid
  sidebar: true,
  smartExtract: true,
  lowSpace: true,
  keepZip: true,
  deleteSourceAfter: false,
  conflict: "ask",          // ask | replace | skip | rename
  format: "zip",
  level: 6,
  verifyAfterCreate: true,
  manifest: true,
  contextMenu: true,
  fileAssociations: true,
  watchFolder: "",
  autoCheckUpdates: true,
  betaChannel: false,
  extractDest: "",
  rarToolPath: "",
};
const state = {
  archive: null,       // {path, name, format, entries, comment, total_size, total_packed, tempPath?}
  password: "",
  cwd: "",             // in-archive folder, "" = root, else "saves/" style with trailing slash
  backStack: [],
  selection: new Set(),// entry paths selected (full in-archive paths)
  sort: { key: "name", dir: 1 },
  view: "table",
  filter: "",
  recents: [],
  favorites: [],
  settings: { ...DEFAULT_SETTINGS },
  jobs: new Map(),     // jobId -> job object
  index: null,         // folder index built once per opened archive
  visibleRows: [],     // rows of the current folder (sorted/filtered)
  renderedCount: 0,    // how many visibleRows are in the DOM (chunked)
  thumbCache: new Map(), // entry path -> thumbnail dataUrl
  update: null,
  stats: null,
  lastClicked: null,   // for shift-select anchor (index into visible rows)
  screen: "home",      // home (hero) | archive — archive stays loaded on Home
};

/* ---------------- Toasts ---------------- */
function toast(msg, kind, actionLabel, actionFn) {
  const root = $("#toast-root");
  const el = document.createElement("div");
  el.className = "toast " + (kind || "ok");
  const icon = kind === "error" ? "i-warn" : kind === "info" ? "i-info" : "i-check";
  el.innerHTML = iconSvg(icon) + `<span>${esc(msg)}</span>` +
    (actionLabel ? `<button>${esc(actionLabel)}</button>` : "") +
    `<button class="toast-x" aria-label="Dismiss">${iconSvg("i-x", "sm")}</button>`;
  const close = () => { el.classList.add("out"); setTimeout(() => el.remove(), 210); };
  el.querySelector(".toast-x").onclick = close;
  if (actionLabel && actionFn) el.querySelector("button").onclick = () => { actionFn(); close(); };
  root.appendChild(el);
  setTimeout(close, kind === "error" ? 7000 : 4200);
}

/* ---------------- Dialog system (modern cards only) ----------------
   Dialog.open({title, icon, iconKind, body (HTML string or node), buttons,
                width:'', dismissible:true, onOpen(card), stacked:false})
   Buttons: [{label, kind:'primary'|'soft'|'destructive', action(close, card), id}]
   Esc / backdrop dismiss when dismissible. Running jobs are never cancelled
   by dismissing — progress dialogs use Hide instead. */
const Dialog = {
  stack: [],
  open(opts) {
    const overlay = document.createElement("div");
    overlay.className = "dialog-overlay";
    const card = document.createElement("div");
    card.className = "dialog-card" + (opts.width ? " " + opts.width : "");
    card.setAttribute("role", "dialog");
    card.setAttribute("aria-modal", "true");
    card.setAttribute("aria-label", opts.title || "Dialog");
    const head = document.createElement("div");
    head.className = "dialog-head";
    head.innerHTML =
      (opts.icon ? `<span class="d-icon ${opts.iconKind || ""}">${iconSvg(opts.icon)}</span>` : "") +
      `<h2>${esc(opts.title || "")}</h2>` +
      (opts.dismissible === false ? "" : `<button class="icon-btn d-close" aria-label="Close">${iconSvg("i-x")}</button>`);
    const body = document.createElement("div");
    body.className = "dialog-body";
    if (typeof opts.body === "string") body.innerHTML = opts.body;
    else if (opts.body) body.appendChild(opts.body);
    const actions = document.createElement("div");
    actions.className = "dialog-actions" + (opts.stacked ? " stacked" : "");
    card.append(head, body, actions);
    overlay.appendChild(card);
    $("#dialog-root").appendChild(overlay);

    const entry = { overlay, card, opts, closed: false };
    const close = (result) => {
      if (entry.closed) return;
      entry.closed = true;
      overlay.classList.add("closing");
      setTimeout(() => overlay.remove(), 160);
      Dialog.stack = Dialog.stack.filter((d) => d !== entry);
      if (opts.onClose) opts.onClose(result);
      if (pendingUpdatePrompt && Dialog.stack.length === 0) setTimeout(maybeAutoUpdatePrompt, 300);
    };
    entry.close = close;

    (opts.buttons || [{ label: "Close", kind: "primary" }]).forEach((b) => {
      const btn = document.createElement("button");
      btn.className = "btn " + (b.kind || "soft");
      btn.textContent = b.label;
      if (b.id) btn.dataset.btnId = b.id;
      if (b.disabled) btn.disabled = true;
      btn.onclick = () => { if (b.action) b.action(close, card); else close(b.label); };
      actions.appendChild(btn);
    });
    if (opts.dismissible !== false) {
      overlay.addEventListener("mousedown", (e) => { if (e.target === overlay) close(undefined); });
      const x = head.querySelector(".d-close");
      if (x) x.onclick = () => close(undefined);
    }
    Dialog.stack.push(entry);
    if (opts.onOpen) opts.onOpen(card, close);
    const first = card.querySelector("input, select, textarea") || actions.querySelector(".btn.primary") || actions.querySelector(".btn");
    if (first) setTimeout(() => first.focus(), 60);
    return entry;
  },
  closeTop() { const t = Dialog.stack[Dialog.stack.length - 1]; if (t && t.opts.dismissible !== false) t.close(undefined); },
};
document.addEventListener("keydown", (e) => { if (e.key === "Escape") Dialog.closeTop(); });

function confirmDialog({ title, body, confirmLabel, cancelLabel, destructive, icon }) {
  return new Promise((resolve) => {
    let decided = false;
    Dialog.open({
      title, icon: icon || (destructive ? "i-warn" : "i-info"), iconKind: destructive ? "danger" : "",
      body: `<p>${body}</p>`,
      buttons: [
        { label: cancelLabel || "Cancel", kind: "soft", action: (c) => { decided = true; resolve(false); c(); } },
        { label: confirmLabel || "OK", kind: destructive ? "destructive" : "primary", action: (c) => { decided = true; resolve(true); c(); } },
      ],
      onClose: () => { if (!decided) resolve(false); },
    });
  });
}
function infoDialog(title, bodyHtml, icon) {
  Dialog.open({ title, icon: icon || "i-info", body: bodyHtml, buttons: [{ label: "OK", kind: "primary" }] });
}
function errorDialog(title, message) {
  Dialog.open({
    title, icon: "i-warn", iconKind: "danger",
    body: `<p>${esc(message)}</p><div class="info-box">${iconSvg("i-info")}<span>If this keeps happening, use <strong>Tools → Report a problem</strong> so it can be fixed.</span></div>`,
    buttons: [
      { label: "Report a problem", kind: "soft", action: (c) => { c(); openReportDialog(); } },
      { label: "OK", kind: "primary" },
    ],
  });
}
function passwordPrompt(title, hint) {
  return new Promise((resolve) => {
    let done = false;
    Dialog.open({
      title: title || "Password needed", icon: "i-lock",
      body: `<p>${esc(hint || "This archive is protected. Enter its password to continue.")}</p>
             <div class="field"><label class="f-label" for="pw-input">Password</label>
             <input class="text-input" id="pw-input" type="password" autocomplete="off"></div>`,
      buttons: [
        { label: "Cancel", kind: "soft", action: (c) => { done = true; resolve(null); c(); } },
        { label: "Unlock", kind: "primary", action: (c, card) => { done = true; resolve(card.querySelector("#pw-input").value); c(); } },
      ],
      onOpen: (card) => {
        card.querySelector("#pw-input").addEventListener("keydown", (e) => {
          if (e.key === "Enter") card.querySelector(".btn.primary").click();
        });
      },
      onClose: () => { if (!done) resolve(null); },
    });
  });
}

/* ---------------- Theme ---------------- */
function effectiveTheme() {
  const t = state.settings.theme || "auto";
  if (t === "auto") return window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
  return t;
}
function applyTheme() {
  document.documentElement.dataset.theme = state.settings.theme || "auto";
  const dark = effectiveTheme() === "dark";
  $("#theme-icon-use").setAttribute("href", dark ? "#i-sun" : "#i-moon");
}
window.matchMedia("(prefers-color-scheme: dark)").addEventListener("change", applyTheme);

/* ---------------- Settings persistence ---------------- */
async function loadSettings() {
  try {
    const s = await call("get_settings", {});
    state.settings = { ...DEFAULT_SETTINGS, ...(s || {}) };
  } catch { state.settings = { ...DEFAULT_SETTINGS }; }
  state.view = state.settings.view || "table";
}
async function saveSettings() {
  try {
    await call("save_settings", { settings: state.settings });
  } catch (e) { /* settings save is best-effort */ }
}

/* ---------------- Archive model: folder index ----------------
   Built once when an archive opens. The old code re-scanned every
   entry for every folder on every render (quadratic on big
   archives); the index makes folder listing O(children). */
function buildFolderIndex(entries) {
  const byPath = new Map();
  const folders = new Map(); // folderPath -> folder row (aggregated)
  const children = new Map(); // folderPath -> direct child rows
  const chainCache = new Map(); // parent folder -> ancestor folder rows
  const fileCount = { n: 0 };
  const ensureFolder = (folderPath, modified) => {
    let f = folders.get(folderPath);
    if (!f) {
      f = { path: folderPath, size: 0, packed_size: 0, is_dir: true, modified: modified || null, method: "Stored", encrypted: false, implicit: true, childCount: 0 };
      folders.set(folderPath, f);
      const parent = folderPath.slice(0, folderPath.lastIndexOf("/", folderPath.length - 2) + 1);
      if (!children.has(parent)) children.set(parent, []);
      children.get(parent).push(f);
      if (parent) ensureFolder(parent, modified);
    }
    return f;
  };
  for (const e of entries) {
    byPath.set(e.path, e);
    if (e.is_dir) {
      const f = ensureFolder(e.path, e.modified);
      f.implicit = false;
      f.modified = e.modified;
      f.method = e.method || "Stored";
      continue;
    }
    fileCount.n++;
    const slash = e.path.lastIndexOf("/");
    const parent = slash === -1 ? "" : e.path.slice(0, slash + 1);
    if (!children.has(parent)) children.set(parent, []);
    children.get(parent).push(e);
    // Aggregate into every ancestor folder (chain cached per parent:
    // archive entries arrive grouped by folder).
    let chain = chainCache.get(parent);
    if (!chain) {
      chain = [];
      let acc = "";
      const parts = parent ? parent.split("/") : [];
      for (let i = 0; i < parts.length - 1; i++) {
        acc += parts[i] + "/";
        chain.push(ensureFolder(acc, e.modified));
      }
      chainCache.set(parent, chain);
    }
    for (const f of chain) {
      f.size += e.size || 0;
      f.packed_size += e.packed_size || 0;
      f.childCount++;
    }
  }
  return { byPath, folders, children, fileCount: fileCount.n };
}
function sortKeyOf(r, key) {
  if (r._sk && r._skKey === key) return r._sk;
  let v;
  if (key === "name") v = displayName(r).toLowerCase();
  else if (key === "size") v = r.size || 0;
  else if (key === "packed") v = r.packed_size || 0;
  else if (key === "type") v = typeOf(r);
  else v = r.modified || "";
  r._sk = v; r._skKey = key;
  return v;
}
function currentChildren() {
  if (!state.archive || !state.index) return [];
  let rows = (state.index.children.get(state.cwd) || []).slice();
  if (state.filter) {
    const q = state.filter.toLowerCase();
    rows = rows.filter((r) => displayName(r).toLowerCase().includes(q));
  }
  const { key, dir } = state.sort;
  const decorated = rows.map((r) => [sortKeyOf(r, key), r]);
  decorated.sort((x, y) => {
    const a = x[1], b = y[1];
    if (a.is_dir !== b.is_dir) return a.is_dir ? -1 : 1; // folders first, WinRAR-style
    return (x[0] < y[0] ? -1 : x[0] > y[0] ? 1 : 0) * dir;
  });
  return decorated.map((d) => d[1]);
}
function displayName(entry) {
  const p = entry.path.replace(/\/$/, "");
  return p.split("/").pop();
}
function visibleFilesRecursive(selectionPaths) {
  // Expand selected folders into their file entries (for extract/delete counts).
  if (!state.archive || !state.index) return [];
  const sel = new Set(selectionPaths);
  const out = [];
  for (const e of state.archive.entries) {
    if (e.is_dir) continue;
    if (sel.has(e.path)) { out.push(e.path); continue; }
    // Walk ancestors: a selected folder covers everything under it.
    let p = e.path;
    let slash = p.lastIndexOf("/");
    while (slash !== -1) {
      if (sel.has(p.slice(0, slash + 1))) { out.push(e.path); break; }
      slash = p.lastIndexOf("/", slash - 1);
    }
  }
  return out;
}

/* ---------------- Rendering ---------------- */
function render() {
  renderTitlebar();
  renderBreadcrumb();
  renderSidebar();
  renderContent();
  renderStatus();
  renderJobs();
  updateToolbarState();
}
function renderTitlebar() {
  const a = state.archive;
  $("#tb-sep").hidden = !a;
  const el = $("#tb-archive");
  el.hidden = !a;
  el.textContent = a ? a.name : "";
  el.title = a ? a.path : "";
  const pill = $("#update-pill");
  pill.hidden = !state.update?.available;
  if (state.update?.available) $("#update-pill-text").textContent = "Update available: v" + state.update.version;
}
function renderBreadcrumb() {
  const nav = $("#breadcrumb");
  const a = state.archive;
  $("#path-full").textContent = a ? a.path : "";
  $("#path-full").title = a ? a.path : "";
  $("#nav-up").disabled = !a || !state.cwd;
  $("#nav-back").disabled = state.backStack.length === 0;
  $("#fav-toggle").disabled = !a;
  $("#fav-toggle").classList.toggle("fav-on", !!a && state.favorites.some((f) => f.path === a.path));
  if (!a) { nav.innerHTML = `<span class="crumb current">${iconSvg("i-archive", "sm")} No archive open</span>`; return; }
  const parts = state.cwd ? state.cwd.replace(/\/$/, "").split("/") : [];
  let html = `<button class="crumb ${parts.length ? "" : "current"}" data-crumb="">${iconSvg("i-archive", "sm")} ${esc(a.name)}</button>`;
  let acc = "";
  parts.forEach((part, i) => {
    acc += part + "/";
    const last = i === parts.length - 1;
    html += `<span class="crumb-sep">${iconSvg("i-chev-r")}</span><button class="crumb ${last ? "current" : ""}" data-crumb="${esc(acc)}">${esc(part)}</button>`;
  });
  nav.innerHTML = html;
  $$(".crumb", nav).forEach((b) => b.onclick = () => navigateTo(b.dataset.crumb, true));
}
function renderSidebar() {
  $("#sidebar").classList.toggle("collapsed", !state.settings.sidebar);
  const rl = $("#recent-list");
  rl.innerHTML = state.recents.length
    ? state.recents.map((r) => `<li data-open="${esc(r.path)}" title="${esc(r.path)}">${iconSvg("i-archive")}<span class="side-name">${esc(r.name)}</span><span class="side-sub">${esc(fmtDate(r.lastOpened).split(" ").slice(0, 3).join(" "))}</span></li>`).join("")
    : `<li class="side-empty">No recent archives yet.</li>`;
  const fl = $("#favorite-list");
  fl.innerHTML = state.favorites.length
    ? state.favorites.map((f) => `<li data-open="${esc(f.path)}" title="${esc(f.path)}">${iconSvg("i-star")}<span class="side-name">${esc(f.name)}</span></li>`).join("")
    : `<li class="side-empty">Star an archive to pin it here.</li>`;
  $$("#recent-list [data-open], #favorite-list [data-open]").forEach((li) => li.onclick = () => openArchive(li.dataset.open));
  const mr = $("#menu-recents");
  if (mr) mr.innerHTML = state.recents.slice(0, 6).map((r) => `<button data-open="${esc(r.path)}"><span class="menu-recent-name">${esc(r.name)}</span></button>`).join("") ||
    `<button disabled>No recent archives</button>`;
  if (mr) $$("#menu-recents [data-open]").forEach((b) => b.onclick = () => { closeMenus(); openArchive(b.dataset.open); });
  const ss = $("#side-stats");
  if (state.stats) {
    ss.innerHTML = `<h3>${iconSvg("i-zap", "sm")} Your space saved</h3>
      <div class="stat-row"><span>Total saved</span><b>${fmtSize(state.stats.spaceSavedBytes)}</b></div>
      <div class="stat-row"><span>Archives created</span><b>${state.stats.archivesCreated}</b></div>
      <div class="stat-row"><span>Files extracted</span><b>${state.stats.filesExtracted}</b></div>`;
  } else ss.innerHTML = "";
  const wr = $("#welcome-recents");
  if (state.recents.length) {
    wr.innerHTML = `<h4>Recent archives</h4><ul>` +
      state.recents.map((r) => `<li data-open="${esc(r.path)}">${iconSvg("i-archive")}<span class="side-name" style="flex:1">${esc(r.name)}</span><span class="muted small">${esc(fmtDate(r.lastOpened))}</span></li>`).join("") + `</ul>`;
    $$("[data-open]", wr).forEach((li) => li.onclick = () => openArchive(li.dataset.open));
  } else wr.innerHTML = "";
}
const RENDER_CHUNK = 200;
function rowHtmlTable(r, i) {
  return `
    <tr data-path="${esc(r.path)}" data-index="${i}" class="${state.selection.has(r.path) ? "selected" : ""}" draggable="${r.is_dir ? "false" : "true"}">
      <td><span class="cell-name">${iconSvg(iconFor(r), r.is_dir ? "folder-ic" : "")}<span class="nm">${esc(displayName(r))}</span>${r.encrypted ? iconSvg("i-lock", "lock-ic") : ""}</span></td>
      <td class="num">${fmtSize(r.size)}</td>
      <td class="num dim">${fmtSize(r.packed_size)}</td>
      <td class="dim">${esc(typeOf(r))}${r.is_dir && r.childCount ? ` · ${r.childCount} file${r.childCount === 1 ? "" : "s"}` : ""}</td>
      <td class="dim">${esc(fmtDate(r.modified))}</td>
    </tr>`;
}
function rowHtmlGrid(r, i) {
  const thumb = state.thumbCache.get(r.path);
  return `
    <div class="grid-tile ${state.selection.has(r.path) ? "selected" : ""}" data-path="${esc(r.path)}" data-index="${i}" draggable="${r.is_dir ? "false" : "true"}">
      <div class="grid-thumb">${thumb ? `<img src="${thumb}" alt="">` : iconSvg(iconFor(r), r.is_dir ? "folder-ic" : "")}</div>
      <div class="grid-name">${esc(displayName(r))}</div>
      <div class="grid-sub">${r.is_dir ? (r.childCount || 0) + " files" : fmtSize(r.size)}</div>
    </div>`;
}
function renderContent() {
  const has = !!state.archive && state.screen !== "home";
  $$(".nav-item").forEach((b) => {
    const on = b.dataset.nav === (has ? "extract" : "home") && (b.dataset.nav === "home" || !!state.archive);
    b.classList.toggle("active", b.dataset.nav === "home" ? !has : false);
    if (b.dataset.nav === "home") b.setAttribute("aria-current", !has ? "page" : "false");
  });
  $("#welcome").hidden = has;
  $("#table-wrap").style.display = has && state.view === "table" ? "" : "none";
  $("#grid-wrap").hidden = !(has && state.view === "grid");
  $("#view-table-btn").classList.toggle("active", state.view === "table");
  $("#view-grid-btn").classList.toggle("active", state.view === "grid");
  if (!has) { state.visibleRows = []; state.renderedCount = 0; return; }
  state.visibleRows = currentChildren();
  state.renderedCount = 0;
  $("#file-tbody").innerHTML = "";
  $("#file-grid").innerHTML = "";
  $("#folder-empty").hidden = state.visibleRows.length > 0;
  $("#grid-empty").hidden = state.visibleRows.length > 0;
  $$("#file-table thead th").forEach((th) => {
    const arrow = th.querySelector(".sort-arrow");
    arrow.innerHTML = th.dataset.sort === state.sort.key
      ? `<svg class="ic" style="width:11px;height:11px;vertical-align:-1px;${state.sort.dir === 1 ? "transform:rotate(180deg)" : ""}"><use href="#i-chev-d"/></svg>` : "";
  });
  appendNextChunk();
}
function appendNextChunk() {
  const rows = state.visibleRows;
  if (state.renderedCount >= rows.length) return;
  const from = state.renderedCount;
  const to = Math.min(rows.length, from + RENDER_CHUNK);
  let html = "";
  if (state.view === "table") {
    for (let i = from; i < to; i++) html += rowHtmlTable(rows[i], i);
    $("#file-tbody").insertAdjacentHTML("beforeend", html);
  } else {
    for (let i = from; i < to; i++) html += rowHtmlGrid(rows[i], i);
    $("#file-grid").insertAdjacentHTML("beforeend", html);
    observeThumbs(from, to);
  }
  state.renderedCount = to;
}
function maybeAppendOnScroll(el) {
  if (!el) return;
  if (el.scrollTop + el.clientHeight > el.scrollHeight - 600) appendNextChunk();
}
/* Thumbnails load only for tiles near the viewport, at most 4 at a
   time, and are cached per archive entry. */
let thumbObserver = null;
let thumbInFlight = 0;
const thumbQueue = [];
function observeThumbs(from, to) {
  if (state.view !== "grid") return;
  if (!thumbObserver) {
    thumbObserver = new IntersectionObserver((hits) => {
      for (const h of hits) {
        if (h.isIntersecting) { thumbObserver.unobserve(h.target); queueThumb(h.target); }
      }
    }, { root: $("#grid-wrap"), rootMargin: "200px" });
  }
  const tiles = $$("#file-grid .grid-tile");
  for (let i = from; i < to && i < tiles.length; i++) {
    const entry = state.visibleRows[i];
    if (entry && typeOf(entry) === "Image" && !state.thumbCache.has(entry.path)) thumbObserver.observe(tiles[i]);
  }
}
function queueThumb(el) {
  thumbQueue.push(el);
  pumpThumbs();
}
async function pumpThumbs() {
  while (thumbInFlight < 4 && thumbQueue.length) {
    const el = thumbQueue.shift();
    const entry = state.visibleRows[Number(el.dataset.index)];
    if (!entry || !el.isConnected) continue;
    thumbInFlight++;
    try {
      const prev = await call("read_entry_preview", { path: state.archive.path, entry: entry.path, password: state.password });
      if (prev?.dataUrl) {
        state.thumbCache.set(entry.path, prev.dataUrl);
        if (el.isConnected) el.querySelector(".grid-thumb").innerHTML = `<img src="${prev.dataUrl}" alt="">`;
      }
    } catch { /* keep icon thumb */ }
    thumbInFlight--;
  }
}
function updateSelectionClasses() {
  $$("#file-tbody tr, #file-grid .grid-tile").forEach((el) => {
    el.classList.toggle("selected", state.selection.has(el.dataset.path));
  });
}
function selectRow(e, el) {
  const idx = Number(el.dataset.index);
  const path = el.dataset.path;
  const rows = state.visibleRows;
  if (e.shiftKey && state.lastClicked != null) {
    const [a, b] = [Math.min(state.lastClicked, idx), Math.max(state.lastClicked, idx)];
    if (!e.ctrlKey && !e.metaKey) state.selection.clear();
    for (let i = a; i <= b; i++) state.selection.add(rows[i].path);
  } else if (e.ctrlKey || e.metaKey) {
    state.selection.has(path) ? state.selection.delete(path) : state.selection.add(path);
    state.lastClicked = idx;
  } else {
    state.selection.clear();
    state.selection.add(path);
    state.lastClicked = idx;
  }
  updateSelectionClasses(); renderStatus(); updateToolbarState();
}
/* One delegated listener set for both views — no per-row wiring,
   so thousands of rows cost nothing to attach. */
function wireContentEvents() {
  const rowOf = (e) => e.target.closest("[data-path]");
  const onClick = (e) => { const el = rowOf(e); if (el) selectRow(e, el); };
  const onDbl = (e) => {
    const el = rowOf(e); if (!el) return;
    const entry = state.visibleRows[Number(el.dataset.index)];
    if (!entry) return;
    if (entry.is_dir) navigateTo(entry.path, true);
    else openEntry(entry);
  };
  const onCtx = (e) => {
    const el = rowOf(e); if (!el) return;
    e.preventDefault();
    const path = el.dataset.path;
    if (!state.selection.has(path)) { state.selection.clear(); state.selection.add(path); updateSelectionClasses(); renderStatus(); updateToolbarState(); }
    showContextMenu(e.clientX, e.clientY);
  };
  const onDrag = async (e) => {
    const el = rowOf(e); if (!el) return;
    const entry = state.visibleRows[Number(el.dataset.index)];
    if (!entry || entry.is_dir) return;
    try {
      const tempPath = await call("prepare_drag_out", { path: state.archive.path, entry: entry.path, password: state.password });
      e.dataTransfer.setData("DownloadURL", `application/octet-stream:${displayName(entry)}:file://${tempPath}`);
      e.dataTransfer.setData("text/plain", tempPath);
      e.dataTransfer.effectAllowed = "copy";
    } catch { /* drag-out unavailable; ignore */ }
  };
  for (const root of [$("#file-tbody"), $("#file-grid")]) {
    root.addEventListener("click", onClick);
    root.addEventListener("dblclick", onDbl);
    root.addEventListener("contextmenu", onCtx);
    root.addEventListener("dragstart", onDrag);
  }
  $("#table-wrap").addEventListener("scroll", () => maybeAppendOnScroll($("#table-wrap")));
  $("#grid-wrap").addEventListener("scroll", () => maybeAppendOnScroll($("#grid-wrap")));
}
function renderStatus() {
  const a = state.archive;
  if (!a) { $("#status-main").textContent = "Ready — open or create an archive"; $("#status-selected").textContent = ""; $("#status-format").textContent = ""; return; }
  const fileCount = state.index ? state.index.fileCount : a.entries.filter((e) => !e.is_dir).length;
  $("#status-main").textContent = `${fileCount} file${fileCount === 1 ? "" : "s"} · ${fmtSize(a.total_size)} → ${fmtSize(a.total_packed)} packed`;
  if (state.selection.size) {
    let bytes = 0;
    for (const p of state.selection) {
      const f = state.index?.folders.get(p);
      if (f) bytes += f.size || 0;
      else bytes += state.index?.byPath.get(p)?.size || 0;
    }
    $("#status-selected").textContent = `${state.selection.size} selected · ${fmtSize(bytes)}`;
  } else $("#status-selected").textContent = "";
  $("#status-format").textContent = a.format || "";
  $("#lowspace-pill").style.display = state.settings.lowSpace ? "" : "none";
}
function updateToolbarState() {
  const has = !!state.archive;
  const sel = state.selection.size > 0;
  const map = { add: true, extract: has, test: has, view: has && sel, delete: has && sel, info: has };
  $$("#toolbar .tool-btn").forEach((b) => { if (b.dataset.act in map) b.disabled = !map[b.dataset.act]; });
}

/* ---------------- Navigation ---------------- */
function navigateTo(cwd, pushBack) {
  if (pushBack && cwd !== state.cwd) state.backStack.push(state.cwd);
  state.cwd = cwd;
  state.selection.clear();
  state.lastClicked = null;
  render();
}
function goUp() {
  if (!state.cwd) return;
  const trimmed = state.cwd.replace(/\/$/, "");
  const i = trimmed.lastIndexOf("/");
  navigateTo(i === -1 ? "" : trimmed.slice(0, i + 1), true);
}
function goBack() {
  const prev = state.backStack.pop();
  if (prev === undefined) return;
  state.cwd = prev;
  state.selection.clear();
  render();
}

/* ---------------- Archive open/close ---------------- */
async function openArchive(path, password) {
  try {
    let info = await call("open_archive", { path, password: password || "" });
    if (info?.needsPassword && !password) {
      const pw = await passwordPrompt("Password needed", `"${baseName(path)}" is password-protected.`);
      if (pw === null) return;
      return openArchive(path, pw);
    }
    state.archive = { ...info, path: info.path || path, name: baseName(info.path || path) };
    state.screen = "archive";
    state.index = buildFolderIndex(state.archive.entries || []);
    state.thumbCache.clear();
    state.password = password || "";
    state.cwd = ""; state.backStack = []; state.selection.clear(); state.filter = "";
    $("#filter-input").value = "";
    await refreshRecentsFavorites();
    render();
    toast(`Opened ${state.archive.name}`, "ok");
  } catch (e) {
    const msg = String(e?.message || e);
    if (/password/i.test(msg) && !password) {
      const pw = await passwordPrompt("Password needed", `"${baseName(path)}" is password-protected.`);
      if (pw !== null) return openArchive(path, pw);
      return;
    }
    errorDialog("Could not open archive", msg);
  }
}
async function pickAndOpen() {
  try {
    const files = await call("pick_files", { multiple: false, directory: false });
    if (files?.length) await openArchive(files[0]);
  } catch (e) { errorDialog("Open failed", String(e?.message || e)); }
}
function closeArchive() {
  state.archive = null; state.index = null; state.thumbCache.clear();
  state.password = ""; state.cwd = ""; state.backStack = []; state.selection.clear();
  render();
}
async function openEntry(entry) {
  if (isArchivePath(entry.path)) { // nested archive
    try {
      const res = await call("open_nested", { path: state.archive.path, entry: entry.path, password: state.password });
      const info = res.info || res;
      state.archive = { ...info, path: res.tempPath || info.path, name: displayName(entry) };
      state.index = buildFolderIndex(state.archive.entries || []);
      state.thumbCache.clear();
      state.cwd = ""; state.backStack = []; state.selection.clear();
      render();
      toast(`Opened nested archive ${displayName(entry)}`, "info");
    } catch (e) { errorDialog("Could not open nested archive", String(e?.message || e)); }
    return;
  }
  openPreviewDialog(entry);
}
async function refreshRecentsFavorites() {
  try {
    state.recents = await call("get_recents", {});
    state.favorites = await call("get_favorites", {});
  } catch { /* keep current */ }
}
async function refreshStats() {
  try {
    state.stats = await call("stats", {});
  } catch { state.stats = null; }
}

/* ---------------- Jobs ---------------- */
function trackJob(jobId, kind, label) {
  const job = { jobId, kind, label, doneBytes: 0, totalBytes: 0, filesDone: 0, filesTotal: 0, bytesPerSec: 0, currentFile: "", state: "running" };
  state.jobs.set(jobId, job);
  renderJobs();
  return job;
}
function renderJobs() {
  const panel = $("#job-panel");
  const active = Array.from(state.jobs.values()).filter((j) => j.state === "running" || j.state === "paused");
  panel.hidden = active.length === 0;
  $("#job-list").innerHTML = active.map((j) => {
    const pct = j.totalBytes ? Math.round((j.doneBytes / j.totalBytes) * 100) : 0;
    return `<div class="job-row" data-job="${esc(j.jobId)}">
      <span class="job-label" title="${esc(j.label)}">${esc(j.label)}</span>
      <span class="job-bar"><span class="progress" style="display:block"><div style="width:${pct}%"></div></span></span>
      <span class="job-meta">${pct}% · ${fmtSize(j.bytesPerSec)}/s · ETA ${fmtEta(j.bytesPerSec ? (j.totalBytes - j.doneBytes) / j.bytesPerSec : NaN)}</span>
      <span class="job-actions">
        <button class="icon-btn sm" data-jact="${j.state === "paused" ? "resume" : "pause"}" title="${j.state === "paused" ? "Resume" : "Pause"}">${iconSvg(j.state === "paused" ? "i-play" : "i-pause", "sm")}</button>
        <button class="icon-btn sm" data-jact="cancel" title="Cancel">${iconSvg("i-x", "sm")}</button>
        <button class="icon-btn sm" data-jact="show" title="Show progress">${iconSvg("i-eye", "sm")}</button>
      </span>
    </div>`;
  }).join("");
  $$("#job-list [data-jact]").forEach((b) => b.onclick = () => {
    const jobId = b.closest(".job-row").dataset.job;
    if (b.dataset.jact === "show") openProgressDialog(jobId);
    else jobControl(b.dataset.jact, jobId);
  });
}
async function jobControl(action, jobId) {
  const job = state.jobs.get(jobId);
  try {
    await call("job_" + action, { jobId });
    if (job) job.state = action === "pause" ? "paused" : action === "resume" ? "running" : job.state;
    renderJobs();
  } catch (e) { toast("Job control failed: " + (e?.message || e), "error"); }
}
function handleJobProgress(p) {
  let job = state.jobs.get(p.jobId);
  if (!job) job = trackJob(p.jobId, "job", "Working…");
  Object.assign(job, { doneBytes: p.doneBytes, totalBytes: p.totalBytes, filesDone: p.filesDone, filesTotal: p.filesTotal, bytesPerSec: p.bytesPerSec, currentFile: p.currentFile });
  if (job.state !== "paused") job.state = "running";
  renderJobs();
  updateProgressDialog(p.jobId);
}
function handleJobDone(p) {
  const job = state.jobs.get(p.jobId);
  if (job) { job.state = "done"; job.report = p.report; }
  renderJobs();
  finishProgressDialog(p.jobId, p.report);
  const r = p.report || {};
  if (job?.onDone) { const cb = job.onDone; job.onDone = null; cb(r); }
  if (job?.kind === "update") handleUpdateJobDone(job, p);
  else if (r.cancelled) toast("Job cancelled", "info");
  else if (r.ok === false) toast("Job finished with problems — see the report", "error", "Details", () => showJobReport(job, r));
  else if (job?.kind === "dupe") openDupeDialog(r);
  else toast(`${job?.label || "Job"} done`, "ok", "Details", () => showJobReport(job, r));
  refreshStats().then(renderSidebar);
  if (pendingUpdateInstall && !jobsRunning()) setTimeout(tryStartPendingUpdateInstall, 600);
  else if (pendingUpdatePrompt && !jobsRunning()) setTimeout(maybeAutoUpdatePrompt, 600);
}
function showJobReport(job, report) {
  const rows = Object.entries(report || {})
    .filter(([k]) => !["groups", "sameNameDifferent", "sameContentDifferentName", "similarPhotos"].includes(k))
    .map(([k, v]) => `<tr><td>${esc(k)}</td><td>${esc(typeof v === "object" ? JSON.stringify(v) : v)}</td></tr>`).join("");
  infoDialog("Job report", `<p><strong>${esc(job?.label || "Job")}</strong></p><table class="kv">${rows || "<tr><td>Result</td><td>Completed</td></tr>"}</table>`, "i-check");
}
async function handleJobConflict(p) {
  const decision = await openConflictDialog(p);
  try { await call("conflict_decide", { jobId: p.jobId, decision: decision.decision, applyAll: decision.applyAll }); }
  catch (e) { toast("Could not send conflict decision", "error"); }
}

/* ---------------- Context menu (modern card menu) ---------------- */
function showContextMenu(x, y) {
  closeMenus();
  const menu = document.createElement("div");
  menu.className = "menu-drop";
  menu.style.cssText = `display:block;position:fixed;left:${x}px;top:${y}px;z-index:90`;
  menu.id = "ctx-menu";
  const selName = baseName(Array.from(state.selection)[0] || state.archive?.name || "archive").replace(/\.[^.]+$/, "");
  menu.innerHTML = `
    <button data-cact="view">${iconSvg("i-eye")} Open</button>
    <button data-cact="extract-here">${iconSvg("i-extract")} Extract Here</button>
    <button data-cact="extract">${iconSvg("i-extract")} Extract to &ldquo;${esc(selName)}&rdquo;</button>
    <button data-cact="add">${iconSvg("i-add")} Add to Archive…</button>
    <div class="menu-sep"></div>
    <button data-cact="dupe">${iconSvg("i-search")} Scan with Dupe Scan</button>
    <button data-cact="phone">${iconSvg("i-phone")} Send to Phone</button>
    <div class="menu-sep"></div>
    <button data-cact="test">${iconSvg("i-test")} Test archive</button>
    <button data-cact="delete">${iconSvg("i-trash")} Delete entries</button>
    <button data-cact="info">${iconSvg("i-info")} Properties</button>`;
  document.body.appendChild(menu);
  $$("[data-cact]", menu).forEach((b) => b.onclick = () => { menu.remove(); doAction(b.dataset.cact); });
  setTimeout(() => document.addEventListener("mousedown", function h(e) {
    if (!menu.contains(e.target)) { menu.remove(); document.removeEventListener("mousedown", h); }
  }), 0);
}
function closeMenus() {
  $$(".menu.open").forEach((m) => m.classList.remove("open"));
  $("#ctx-menu")?.remove();
}

/* ---------------- Progress dialog ---------------- */
let progressDlg = null; // {entry, jobId}
function openProgressDialog(jobId) {
  if (progressDlg && !progressDlg.entry.closed) { progressDlg.jobId = jobId; updateProgressDialog(jobId, true); return; }
  const job = state.jobs.get(jobId);
  const entry = Dialog.open({
    title: job?.label || "Working…", icon: "i-zap", dismissible: false, width: "wide",
    body: `<div class="prog-hero"><img src="ziprar-icon.png" alt=""><div>
             <div class="prog-pct" id="prog-pct">0%</div>
             <div class="prog-file" id="prog-file">Starting…</div></div></div>
           <div class="progress big" role="progressbar" aria-label="Job progress" aria-valuemin="0" aria-valuemax="100" aria-valuenow="0" id="prog-track"><div id="prog-bar" style="width:0%"></div></div>
           <div class="prog-meta" id="prog-meta"></div>
           <div class="queue-list" id="prog-queue"></div>`,
    buttons: [
      { label: "Run in background", kind: "soft", id: "hide", action: (c) => { progressDlg = null; c(); toast("Working in the background — see the Jobs panel below", "info"); } },
      { label: "Pause", kind: "soft", id: "pause", action: (c, card) => {
          const j = state.jobs.get(progressDlg.jobId);
          jobControl(j?.state === "paused" ? "resume" : "pause", progressDlg.jobId);
          setTimeout(() => { const b = card.querySelector('[data-btn-id="pause"]'); if (b) b.textContent = state.jobs.get(progressDlg.jobId)?.state === "paused" ? "Resume" : "Pause"; }, 60);
        } },
      { label: "Cancel", kind: "destructive", id: "cancel", action: async (c) => {
          const j = state.jobs.get(progressDlg.jobId);
          const isUpdate = j?.kind === "update";
          const ok = await confirmDialog({
            title: isUpdate ? "Cancel the update download?" : "Cancel this job?",
            body: isUpdate ? "The partial download will be deleted and nothing will be installed. You can update later from Check for updates." : "Files already finished stay as they are. The rest will not be processed.",
            confirmLabel: isUpdate ? "Cancel download" : "Cancel job", destructive: true,
          });
          if (ok) jobControl("cancel", progressDlg.jobId);
        } },
    ],
    onClose: () => { progressDlg = null; },
  });
  progressDlg = { entry, jobId };
  updateProgressDialog(jobId, true);
}
function updateProgressDialog(jobId, force) {
  if (!progressDlg || progressDlg.entry.closed) return;
  if (!force && progressDlg.jobId !== jobId) { renderProgressQueue(); return; }
  const job = state.jobs.get(progressDlg.jobId);
  if (!job) return;
  const card = progressDlg.entry.card;
  const pct = job.totalBytes ? Math.round((job.doneBytes / job.totalBytes) * 100) : 0;
  const bar = card.querySelector("#prog-bar");
  if (bar) bar.style.width = pct + "%";
  const pctEl = card.querySelector("#prog-pct");
  if (pctEl) pctEl.textContent = pct + "%";
  card.querySelector("#prog-track")?.setAttribute("aria-valuenow", String(pct));
  const fileEl = card.querySelector("#prog-file");
  if (fileEl) fileEl.textContent = job.state === "paused" ? "Paused" : (job.currentFile || "Working…");
  const meta = card.querySelector("#prog-meta");
  if (meta) meta.innerHTML = `<span><b>${pct}%</b> · ${fmtSize(job.doneBytes)} of ${fmtSize(job.totalBytes)}</span>
    <span>Speed <b>${fmtSize(job.bytesPerSec)}/s</b></span>
    <span>ETA <b>${fmtEta(job.bytesPerSec ? (job.totalBytes - job.doneBytes) / job.bytesPerSec : NaN)}</b></span>
    <span>Files <b>${job.filesDone} / ${job.filesTotal}</b></span>`;
  const title = card.querySelector(".dialog-head h2");
  if (title) title.textContent = `${job.label} — ${pct}%`;
  renderProgressQueue();
}
function renderProgressQueue() {
  if (!progressDlg || progressDlg.entry.closed) return;
  const q = progressDlg.entry.card.querySelector("#prog-queue");
  if (!q) return;
  const others = Array.from(state.jobs.values()).filter((j) => (j.state === "running" || j.state === "paused") && j.jobId !== progressDlg.jobId);
  q.innerHTML = others.length
    ? `<h5>Also in queue</h5>` + others.map((j) => {
        const pct = j.totalBytes ? Math.round((j.doneBytes / j.totalBytes) * 100) : 0;
        return `<div class="queue-item"><span class="q-label">${esc(j.label)}</span><span class="progress"><div style="width:${pct}%"></div></span><span>${pct}%</span></div>`;
      }).join("")
    : "";
}
function finishProgressDialog(jobId, report) {
  if (!progressDlg || progressDlg.jobId !== jobId || progressDlg.entry.closed) return;
  const job = state.jobs.get(jobId);
  const entry = progressDlg.entry;
  progressDlg = null;
  entry.close();
  if (report?.cancelled) return;
  if (job?.kind === "dupe") return; // dupe dialog opens from handleJobDone
  if (job?.kind === "update") return; // update result card opens from handleUpdateJobDone
  showJobReport(job, report);
}

/* ---------------- Conflict dialog ---------------- */
function openConflictDialog(p) {
  return new Promise((resolve) => {
    let done = false;
    const decide = (decision) => (c, card) => {
      done = true;
      resolve({ decision, applyAll: card.querySelector("#cf-apply-all").checked });
      c();
    };
    Dialog.open({
      title: "File already exists", icon: "i-warn", iconKind: "warn", width: "wide", dismissible: false,
      body: `<p><strong>${esc(baseName(p.file))}</strong> already exists in the destination. What should Archiver do?</p>
        <div class="conflict-grid">
          <div class="conflict-side"><h5>Existing file</h5>
            <div class="cs-row"><span>Size</span><b>${fmtSize(p.existingSize)}</b></div>
            <div class="cs-row"><span>Modified</span><b>${esc(fmtDate(p.existingModified))}</b></div></div>
          <div class="conflict-side"><h5>From archive</h5>
            <div class="cs-row"><span>Size</span><b>${fmtSize(p.newSize)}</b></div>
            <div class="cs-row"><span>Modified</span><b>${esc(fmtDate(p.newModified))}</b></div></div>
        </div>
        <label class="check-row"><input type="checkbox" id="cf-apply-all"><span class="cr-text">Apply to all remaining conflicts</span></label>`,
      buttons: [
        { label: "Skip", kind: "soft", action: decide("skip") },
        { label: "Keep both (rename)", kind: "soft", action: decide("rename") },
        { label: "Replace", kind: "primary", action: decide("replace") },
      ],
      onClose: () => { if (!done) resolve({ decision: "skip", applyAll: false }); },
    });
  });
}

/* ---------------- Extract dialog ---------------- */
function openExtractDialog(opts) {
  if (!state.archive) { toast("Open an archive first", "info"); return; }
  const s = state.settings;
  const selCount = state.selection.size;
  const defaultDest = s.extractDest || dirName(state.archive.path);
  Dialog.open({
    title: "Extract Archive", icon: "i-extract", width: "wide",
    body: `
      <div class="field"><label class="f-label">Archive</label><div class="src-item">${iconSvg("i-archive")}<span class="sp" title="${esc(state.archive.path)}">${esc(state.archive.path)}</span></div></div>
      <div class="field"><label class="f-label">Extract to</label>
        <div class="input-row"><input class="text-input" id="ex-dest" value="${esc(defaultDest)}">
        <button class="btn soft small" id="ex-browse">Browse…</button></div></div>
      <div class="field"><label class="f-label">What to extract</label>
        <div class="radio-row" id="ex-scope">
          <button class="radio-pill ${selCount ? "" : "on"}" data-scope="all">Everything</button>
          <button class="radio-pill ${selCount ? "on" : ""}" data-scope="selected" ${selCount ? "" : "disabled style='opacity:.45'"}>Selected (${selCount})</button>
          <button class="radio-pill" data-scope="folder">This folder</button>
        </div></div>
      <div class="field"><label class="f-label">If a file already exists</label>
        <div class="radio-row" id="ex-conflict">
          <button class="radio-pill ${s.conflict === "ask" ? "on" : ""}" data-c="ask">Ask me</button>
          <button class="radio-pill ${s.conflict === "replace" ? "on" : ""}" data-c="replace">Replace</button>
          <button class="radio-pill ${s.conflict === "skip" ? "on" : ""}" data-c="skip">Skip</button>
          <button class="radio-pill ${s.conflict === "rename" ? "on" : ""}" data-c="rename">Keep both</button>
        </div></div>
      <div class="d-section"><h4>Options</h4>
        <div class="switch-row"><span class="sw-text">Smart extract<small>Skip the extra folder when the archive has one root folder, so files land directly in the destination.</small></span>
          <label class="switch"><input type="checkbox" id="ex-smart" ${s.smartExtract ? "checked" : ""}><span class="track"></span></label></div>
        <div class="switch-row"><span class="sw-text">Low-space mode<small>Extract file by file and shrink the archive as it goes. Works even when free space is tight.</small></span>
          <label class="switch"><input type="checkbox" id="ex-lowspace" ${s.lowSpace ? "checked" : ""}><span class="track"></span></label></div>
        <div class="switch-row" id="ex-keepzip-row"><span class="sw-text">Keep the original archive<small>Low-space mode removes extracted parts. Turn this on to keep an untouched copy of the archive.</small></span>
          <label class="switch"><input type="checkbox" id="ex-keepzip" ${s.keepZip ? "checked" : ""}><span class="track"></span></label></div>
        <div class="switch-row"><span class="sw-text">Rescue mode<small>Best effort for damaged archives: skip unreadable parts and save everything else.</small></span>
          <label class="switch"><input type="checkbox" id="ex-rescue"><span class="track"></span></label></div>
        <div class="switch-row"><span class="sw-text">Delete archive after extraction</span>
          <label class="switch"><input type="checkbox" id="ex-delete" ${s.deleteSourceAfter ? "checked" : ""}><span class="track"></span></label></div>
        <div class="warn-box" id="ex-delete-warn" hidden>${iconSvg("i-warn")}<span>The archive file will be <strong>permanently deleted</strong> after a successful extraction. This cannot be undone.</span></div>
      </div>`,
    buttons: [
      { label: "Cancel", kind: "soft" },
      { label: "Extract Now", kind: "primary", action: async (c, card) => {
          const dest = card.querySelector("#ex-dest").value.trim();
          if (!dest) { toast("Choose a destination folder", "error"); return; }
          const scope = card.querySelector("#ex-scope .on")?.dataset.scope || "all";
          const conflict = card.querySelector("#ex-conflict .on")?.dataset.c || "ask";
          const lowSpace = card.querySelector("#ex-lowspace").checked;
          const del = card.querySelector("#ex-delete").checked;
          if (del) {
            const ok = await confirmDialog({ title: "Delete the archive after?", body: `<strong>${esc(state.archive.name)}</strong> will be permanently deleted once extraction succeeds.`, confirmLabel: "Yes, delete it", destructive: true });
            if (!ok) return;
          }
          const selection = scope === "selected" ? visibleFilesRecursive(Array.from(state.selection))
            : scope === "folder" ? visibleFilesRecursive([state.cwd || ""]) : [];
          c();
          startExtract({ dest, selection, conflict, smart: card.querySelector("#ex-smart").checked, lowSpace,
            keepZip: card.querySelector("#ex-keepzip").checked, deleteSource: del, rescue: card.querySelector("#ex-rescue").checked });
        } },
    ],
    onOpen: (card) => {
      const wirePills = (sel) => $$(sel + " .radio-pill", card).forEach((b) => b.onclick = () => {
        $$(sel + " .radio-pill", card).forEach((x) => x.classList.remove("on")); b.classList.add("on");
      });
      wirePills("#ex-scope"); wirePills("#ex-conflict");
      card.querySelector("#ex-browse").onclick = async () => {
        const picked = await call("pick_files", { multiple: false, directory: true });
        if (picked?.length) card.querySelector("#ex-dest").value = picked[0];
      };
      const syncRows = () => {
        card.querySelector("#ex-keepzip-row").style.opacity = card.querySelector("#ex-lowspace").checked ? "1" : "0.45";
        card.querySelector("#ex-delete-warn").hidden = !card.querySelector("#ex-delete").checked;
      };
      card.querySelector("#ex-lowspace").onchange = syncRows;
      card.querySelector("#ex-delete").onchange = syncRows;
      syncRows();
      if (opts?.here) card.querySelector("#ex-dest").value = dirName(state.archive.path);
    },
  });
}
/* Explorer right-click "Extract here / to folder via ZipRAR":
   open each archive (password prompt included), then extract with
   the saved conflict policy so overwrite prompts match the GUI. */
const explorerExtractQueue = [];
let explorerExtractBusy = false;
function queueExplorerExtract(paths, mode) {
  for (const p of paths) explorerExtractQueue.push({ path: p, mode });
  pumpExplorerExtract();
}
async function pumpExplorerExtract() {
  if (explorerExtractBusy) return;
  explorerExtractBusy = true;
  while (explorerExtractQueue.length) {
    const { path, mode } = explorerExtractQueue.shift();
    await openArchive(path);
    if (!state.archive || state.archive.path !== path) continue; // cancelled password / open failed
    const parent = dirName(path);
    const sep = path.includes("\\") ? "\\" : "/";
    const dest = mode === "folder" ? parent + sep + baseName(path).replace(/\.[^.]+$/, "") : parent;
    const s = state.settings;
    await startExtract({ dest, selection: [], conflict: s.conflict || "ask", smart: s.smartExtract,
      lowSpace: s.lowSpace, keepZip: s.keepZip, deleteSource: false, rescue: false });
    await waitForExtractJob();
  }
  explorerExtractBusy = false;
}
function waitForExtractJob() {
  return new Promise((resolve) => {
    const check = () => {
      const running = Array.from(state.jobs.values()).some((j) => j.kind === "extract" && (j.state === "running" || j.state === "paused"));
      if (running) setTimeout(check, 300);
      else resolve();
    };
    setTimeout(check, 300);
  });
}
async function startExtract(o) {
  const label = `Extracting ${state.archive.name}`;
  try {
    const jobId = await call("extract", {
      path: state.archive.path, dest: o.dest, selection: o.selection, password: state.password,
      conflict: o.conflict, smart: o.smart, lowSpace: o.lowSpace, keepZip: o.keepZip,
      deleteSource: o.deleteSource, rescue: o.rescue,
    });
    trackJob(jobId, "extract", label);
    openProgressDialog(jobId);
  } catch (e) { errorDialog("Extraction could not start", String(e?.message || e)); }
}

/* ---------------- RAR creation (user's own RARLAB Rar) ---------------- */
async function refreshRarStatus(el) {
  if (!el) return;
  try {
    const st = await call("rar_tool_status", {});
    el.textContent = st.found
      ? `Found Rar${st.version ? " " + st.version : ""} at ${st.path}.`
      : "Rar was not found on this PC yet — you will be asked to locate it.";
    return st;
  } catch { el.textContent = "Could not check for Rar."; return null; }
}
/* Download the official Rar installer from rarlab.com and launch
   it (Rar is RARLAB's product — free 40-day trial, then a licence
   is required by RARLAB; ZipRAR itself is free and never bundles
   Rar). Resolves true when Rar is detected afterwards. */
function installRarNow() {
  return new Promise(async (resolve) => {
    try {
      const jobId = await call("install_rar", {});
      const job = trackJob(jobId, "rar-install", "Installing RARLAB Rar");
      job.onDone = async (r) => {
        let ok = !!r?.rarInstalled;
        if (!ok) {
          try { const st = await call("rar_tool_status", {}); ok = !!st?.found; } catch { /* keep false */ }
        }
        if (ok) toast("RARLAB Rar installed — RAR creation is ready", "ok");
        else toast("Rar was not installed. ZIP and 7z creation still work; you can install Rar later from rarlab.com.", "error");
        resolve(ok);
      };
      openProgressDialog(jobId);
    } catch (e) {
      errorDialog("Rar install could not start", String(e?.message || e));
      resolve(false);
    }
  });
}
/* Returns true when Rar is available. When it is not, shows the
   modern explainer dialog: install Rar now (downloads the
   official installer from rarlab.com), locate rar.exe, get Rar
   from rarlab.com, or fall back to ZIP (onUseZip). */
function ensureRarTool(onUseZip) {
  return new Promise(async (resolve) => {
    let st = null;
    try { st = await call("rar_tool_status", {}); } catch { st = null; }
    if (st?.found) { resolve(true); return; }
    let decided = false;
    Dialog.open({
      title: "RAR creation needs Rar", icon: "i-archive",
      body: `<p>Creating <strong>.rar</strong> files uses <strong>RARLAB's Rar</strong> tool — the same engine inside WinRAR. Rar is RARLAB's product (free 40-day trial, then a licence is required by RARLAB). ZipRAR itself is free and never bundles Rar.</p>
             <p>Rar was not found on this PC. <strong>Install Rar now</strong> downloads the official installer from rarlab.com and runs it. ZIP and 7z creation work without it.</p>`,
      buttons: [
        { label: "Cancel", kind: "soft", action: (c) => { decided = true; resolve(false); c(); } },
        { label: "Use ZIP instead", kind: "soft", action: (c) => { decided = true; if (onUseZip) onUseZip(); resolve(false); c(); } },
        { label: "Get Rar from rarlab.com", kind: "soft", action: () => { openExternal("https://www.rarlab.com/download.htm"); } },
        { label: "Install Rar now", kind: "primary", action: async (c) => {
            decided = true; c();
            const ok = await installRarNow();
            resolve(ok);
          } },
        { label: "Locate rar.exe…", kind: "soft", action: async (c) => {
            const picked = await call("pick_files", { multiple: false, directory: false });
            if (!picked?.length) return;
            try {
              const st2 = await call("set_rar_tool_path", { path: picked[0] });
              if (st2?.found) { decided = true; toast(`Rar found: ${st2.path}`, "ok"); resolve(true); c(); }
              else toast("That file does not look like Rar. Pick Rar.exe from the WinRAR folder.", "error");
            } catch (e) { toast(String(e?.message || e), "error"); }
          } },
      ],
      onClose: () => { if (!decided) resolve(false); },
    });
  });
}

/* ---------------- Create archive dialog ---------------- */
const LEVELS = ["Store (no compression)", "Fastest", "Fast", "Normal", "Good", "Better", "Best", "Ultra"];
const PRESETS = {
  "Game Backup": { format: "7z", level: 6, manifest: true, hint: "Saves + game files, smallest size, with a SHA-256 manifest so restores can be verified." },
  "Documents": { format: "zip", level: 4, manifest: false, hint: "Everyday documents. ZIP opens anywhere, even without Archiver." },
  "Photos": { format: "zip", level: 1, manifest: false, hint: "Photos barely compress, so this packs fast and keeps quality untouched." },
};
function openCreateDialog(prefillSources) {
  const s = state.settings;
  let sources = prefillSources ? [...prefillSources] : [];
  const smartBase = sources.length ? baseName(sources[0]).replace(/\.[^.]+$/, "") : "Archive";
  const renderSources = (card) => {
    const box = card.querySelector("#cr-sources");
    box.innerHTML = sources.length
      ? sources.map((p, i) => `<div class="src-item">${iconSvg(isArchivePath(p) ? "i-archive" : "i-file")}<span class="sp" title="${esc(p)}">${esc(p)}</span><button class="icon-btn sm" data-rm="${i}" title="Remove">${iconSvg("i-x", "sm")}</button></div>`).join("")
      : `<div class="src-item muted">No files yet — add files or a folder.</div>`;
    $$("[data-rm]", box).forEach((b) => b.onclick = () => { sources.splice(Number(b.dataset.rm), 1); renderSources(card); syncName(card); });
  };
  const syncName = (card) => {
    const nameInput = card.querySelector("#cr-name");
    if (!nameInput.dataset.touched) {
      const base = sources.length ? baseName(sources[0]).replace(/\.[^.]+$/, "") : "Archive";
      nameInput.value = `${base}_${todayStamp()}`;
    }
    syncOut(card);
  };
  const syncOut = (card) => {
    const fmt = card.querySelector("#cr-format .on")?.dataset.f || "zip";
    const ext = fmt === "sfx" ? "exe" : fmt;
    const dir = sources.length ? dirName(sources[0]) : "";
    const sep = dir.includes("\\") ? "\\" : "/";
    card.querySelector("#cr-out").value = (dir ? dir + sep : "") + `${card.querySelector("#cr-name").value || "Archive"}.${ext}`;
    // SFX takes only sources/out/level/password — hide split, comment, verify/manifest.
    const isSfx = fmt === "sfx";
    card.querySelector("#cr-split-field").style.display = isSfx ? "none" : "";
    card.querySelector("#cr-comment-field").style.display = isSfx ? "none" : "";
    card.querySelector("#cr-safety").style.display = isSfx ? "none" : "";
    card.querySelector("#cr-sfx-note").hidden = !isSfx;
    const isRar = fmt === "rar";
    card.querySelector("#cr-rar-note").hidden = !isRar;
    card.querySelector("#cr-rar-opts").hidden = !isRar;
    if (isRar) refreshRarStatus(card.querySelector("#cr-rar-status"));
  };
  Dialog.open({
    title: "Create Archive", icon: "i-add", width: "wide",
    body: `
      <div class="field"><label class="f-label">Files and folders</label>
        <div class="src-list" id="cr-sources"></div>
        <div style="display:flex;gap:7px"><button class="btn soft small" id="cr-add-files">Add files…</button>
        <button class="btn soft small" id="cr-add-folder">Add folder…</button></div></div>
      <div class="field"><label class="f-label">Preset</label>
        <div class="radio-row" id="cr-preset">
          <button class="radio-pill on" data-p="">Custom</button>
          ${Object.keys(PRESETS).map((p) => `<button class="radio-pill" data-p="${esc(p)}">${esc(p)}</button>`).join("")}
        </div><div class="f-hint" id="cr-preset-hint">Pick a preset or set everything yourself.</div></div>
      <div class="field"><label class="f-label">Archive name</label>
        <input class="text-input" id="cr-name" value="${esc(smartBase + "_" + todayStamp())}">
        <div class="f-hint">Saved as <span class="mono" id="cr-out-preview"></span></div>
        <input type="hidden" id="cr-out"></div>
      <div class="field"><label class="f-label">Format</label>
        <div class="radio-row" id="cr-format">
          <button class="radio-pill ${s.format === "zip" ? "on" : ""}" data-f="zip">ZIP (best compatibility)</button>
          <button class="radio-pill ${s.format === "7z" ? "on" : ""}" data-f="7z">7z (smaller)</button>
          <button class="radio-pill ${s.format === "rar" ? "on" : ""}" data-f="rar">RAR (better compression)</button>
          <button class="radio-pill" data-f="sfx">Self-extracting (.exe)</button>
        </div>
        <div class="info-box" id="cr-rar-note" hidden>${iconSvg("i-info")}<span>RAR creation uses <strong>RARLAB's Rar</strong> on your PC (free 40-day trial, then a licence is required by RARLAB). ZipRAR never bundles it. <span id="cr-rar-status">Checking for Rar…</span></span></div>
        <div class="info-box" id="cr-sfx-note" hidden>${iconSvg("i-info")}<span>A self-extracting archive is a Windows <strong>.exe</strong> that unpacks itself — the person receiving it does not need Archiver or WinRAR. On Linux, Archiver still produces the same Windows .exe for Windows recipients.</span></div></div>
      <div class="d-section" id="cr-rar-opts" hidden><h4>RAR options</h4>
        <div class="switch-row"><span class="sw-text">Solid archive<small>Packs files together for a smaller archive; slower to update later.</small></span>
          <label class="switch"><input type="checkbox" id="cr-rar-solid"><span class="track"></span></label></div>
        <div class="switch-row"><span class="sw-text">Recovery record<small>Adds repair data (3% larger) so a damaged archive can be fixed.</small></span>
          <label class="switch"><input type="checkbox" id="cr-rar-recovery"><span class="track"></span></label></div>
        <div class="switch-row"><span class="sw-text">Encrypt file names<small>With a password, also hides the file names inside (header encryption).</small></span>
          <label class="switch"><input type="checkbox" id="cr-rar-headers" checked><span class="track"></span></label></div>
      </div>
      <div class="field"><label class="f-label">Compression level</label>
        <div class="range-row"><input type="range" id="cr-level" min="0" max="7" step="1" value="${s.level}"><span class="range-val" id="cr-level-val"></span></div>
        <div class="f-hint">Higher = smaller file, slower to pack. Store keeps files as-is.</div></div>
      <div class="field"><label class="f-label">Password (optional)</label>
        <div class="input-row"><input class="text-input" id="cr-pw" type="password" placeholder="Leave empty for no password" autocomplete="new-password">
        <input class="text-input" id="cr-pw2" type="password" placeholder="Repeat password" autocomplete="new-password"></div>
        <div class="f-hint" id="cr-pw-hint">Anyone with the password can open it. There is no recovery if you forget it.</div></div>
      <div class="field" id="cr-split-field"><label class="f-label">Split into parts (optional)</label>
        <div class="input-row"><input class="text-input" id="cr-split" type="number" min="0" placeholder="0 = one file" style="flex:0 0 130px">
        <select class="select-input" id="cr-split-unit" style="flex:0 0 90px"><option value="1048576">MB</option><option value="1073741824">GB</option></select>
        <span class="muted small" style="align-self:center">For sending in chunks (email, chat limits).</span></div></div>
      <div class="field" id="cr-comment-field"><label class="f-label">Comment (optional)</label>
        <textarea class="textarea-input" id="cr-comment" placeholder="A note stored inside the archive"></textarea></div>
      <div class="d-section" id="cr-safety"><h4>Safety</h4>
        <div class="switch-row"><span class="sw-text">Verify after creating<small>Re-reads the finished archive and checks every file.</small></span>
          <label class="switch"><input type="checkbox" id="cr-verify" ${s.verifyAfterCreate ? "checked" : ""}><span class="track"></span></label></div>
        <div class="switch-row"><span class="sw-text">Include SHA-256 manifest<small>Stores a fingerprint of every file, so damage is detectable later.</small></span>
          <label class="switch"><input type="checkbox" id="cr-manifest" ${s.manifest ? "checked" : ""}><span class="track"></span></label></div>
      </div>`,
    buttons: [
      { label: "Cancel", kind: "soft" },
      { label: "Create Archive", kind: "primary", action: async (c, card) => {
          if (!sources.length) { toast("Add at least one file or folder", "error"); return; }
          const pw = card.querySelector("#cr-pw").value;
          if (pw && pw !== card.querySelector("#cr-pw2").value) { toast("Passwords do not match", "error"); card.querySelector("#cr-pw2").focus(); return; }
          const fmt = card.querySelector("#cr-format .on")?.dataset.f || "zip";
          const splitVal = Number(card.querySelector("#cr-split").value || 0);
          const splitSize = splitVal > 0 ? splitVal * Number(card.querySelector("#cr-split-unit").value) : 0;
          const out = card.querySelector("#cr-out").value;
          const level = Number(card.querySelector("#cr-level").value);
          const comment = card.querySelector("#cr-comment").value;
          const verify = card.querySelector("#cr-verify").checked;
          const manifest = card.querySelector("#cr-manifest").checked;
          const rarSolid = card.querySelector("#cr-rar-solid")?.checked || false;
          const rarRecovery = card.querySelector("#cr-rar-recovery")?.checked || false;
          const rarHeaders = card.querySelector("#cr-rar-headers")?.checked ?? true;
          if (fmt === "rar") {
            const ok = await ensureRarTool(() => {
              $$("#cr-format .radio-pill", card).forEach((x) => x.classList.toggle("on", x.dataset.f === "zip"));
              syncOut(card);
              card.querySelector("#cr-out-preview").textContent = card.querySelector("#cr-out").value;
            });
            if (!ok) return;
          }
          c();
          if (fmt === "sfx") {
            // Self-extracting .exe: create_sfx returns {out, bytes} directly (no job).
            toast(`Building self-extracting ${baseName(out)}…`, "info");
            try {
              const r = await call("create_sfx", { sources, out, level, password: pw });
              infoDialog("Self-extracting archive ready",
                `<p><strong>${esc(baseName(r.out || out))}</strong> is ready (${fmtSize(r.bytes)}).</p>
                 <p>Send this one file to anyone on Windows — double-clicking it unpacks the contents, no archiver needed.${pw ? " They will be asked for the password you set." : ""}</p>
                 <p class="mono">${esc(r.out || out)}</p>`, "i-check");
              refreshRecentsFavorites().then(renderSidebar);
            } catch (e) { errorDialog("Could not create self-extracting archive", String(e?.message || e)); }
            return;
          }
          const label = `Creating ${baseName(out)}`;
          try {
            const jobId = await call("create_archive", {
              sources, out, format: fmt, level,
              password: pw, splitSize, comment,
              verify, manifest,
              solid: rarSolid,
              recoveryRecord: rarRecovery,
              encryptHeaders: rarHeaders,
            });
            trackJob(jobId, "create", label);
            openProgressDialog(jobId);
          } catch (e) { errorDialog("Could not create archive", String(e?.message || e)); }
        } },
    ],
    onOpen: (card) => {
      renderSources(card); syncOut(card);
      card.querySelector("#cr-out-preview").textContent = card.querySelector("#cr-out").value;
      const levelEl = card.querySelector("#cr-level");
      const showLevel = () => card.querySelector("#cr-level-val").textContent = LEVELS[Number(levelEl.value)];
      levelEl.oninput = showLevel; showLevel();
      card.querySelector("#cr-name").addEventListener("input", (e) => { e.target.dataset.touched = "1"; syncOut(card); card.querySelector("#cr-out-preview").textContent = card.querySelector("#cr-out").value; });
      const wire = (sel, fn) => $$(sel + " .radio-pill", card).forEach((b) => b.onclick = () => { $$(sel + " .radio-pill", card).forEach((x) => x.classList.remove("on")); b.classList.add("on"); fn && fn(b); });
      wire("#cr-format", () => { syncOut(card); card.querySelector("#cr-out-preview").textContent = card.querySelector("#cr-out").value; });
      wire("#cr-preset", (b) => {
        const p = PRESETS[b.dataset.p];
        card.querySelector("#cr-preset-hint").textContent = p ? p.hint : "Pick a preset or set everything yourself.";
        if (p) {
          $$( "#cr-format .radio-pill", card).forEach((x) => x.classList.toggle("on", x.dataset.f === p.format));
          levelEl.value = p.level; showLevel();
          card.querySelector("#cr-manifest").checked = p.manifest;
          syncOut(card); card.querySelector("#cr-out-preview").textContent = card.querySelector("#cr-out").value;
        }
      });
      card.querySelector("#cr-add-files").onclick = async () => {
        const picked = await call("pick_files", { multiple: true, directory: false });
        if (picked?.length) { sources.push(...picked); renderSources(card); syncName(card); card.querySelector("#cr-out-preview").textContent = card.querySelector("#cr-out").value; }
      };
      card.querySelector("#cr-add-folder").onclick = async () => {
        const picked = await call("pick_files", { multiple: false, directory: true });
        if (picked?.length) { sources.push(...picked); renderSources(card); syncName(card); card.querySelector("#cr-out-preview").textContent = card.querySelector("#cr-out").value; }
      };
    },
  });
}

/* ---------------- Preview (View) ---------------- */
async function openPreviewDialog(entry) {
  let prev;
  try {
    prev = await call("read_entry_preview", { path: state.archive.path, entry: entry.path, password: state.password });
  } catch (e) { errorDialog("Could not preview file", String(e?.message || e)); return; }
  let body = "";
  if (prev.kind === "text") body = `<div class="preview-text">${esc(prev.text || "")}</div>`;
  else if (prev.kind === "image") body = `<img class="preview-img" src="${prev.dataUrl}" alt="${esc(displayName(entry))}">`;
  else if (prev.kind === "media") body = `<div class="info-box">${iconSvg("i-media")}<span>Media preview plays from a temporary copy${prev.tempPath ? ` (<span class="mono">${esc(prev.tempPath)}</span>)` : ""}. Use <strong>Extract</strong> to keep a permanent copy.</span></div><video class="preview-media" controls src="file://${esc(prev.tempPath || "")}"></video>`;
  else body = `<p>This is a binary file, so there is no readable preview.</p><table class="kv"><tr><td>Name</td><td>${esc(displayName(entry))}</td></tr><tr><td>Size</td><td>${fmtSize(entry.size)}</td></tr><tr><td>Type</td><td>${esc(typeOf(entry))}</td></tr><tr><td>Method</td><td>${esc(entry.method || "—")}</td></tr></table>`;
  Dialog.open({
    title: displayName(entry), icon: iconFor(entry), width: "wide", body,
    buttons: [
      { label: "Extract this file", kind: "soft", action: (c) => { state.selection.clear(); state.selection.add(entry.path); c(); openExtractDialog(); } },
      { label: "Close", kind: "primary" },
    ],
  });
}



/* ---------------- Test / Info / Delete ---------------- */
async function testArchive() {
  if (!state.archive) return;
  toast("Testing archive…", "info");
  try {
    const r = await call("test_archive", { path: state.archive.path, password: state.password });
    if (r.ok) infoDialog("Test passed", `<p>All <strong>${r.entriesTested}</strong> files in <strong>${esc(state.archive.name)}</strong> read correctly. No damage found.</p>`, "i-check");
    else Dialog.open({
      title: "Test found problems", icon: "i-warn", iconKind: "danger", width: "wide",
      body: `<p>${r.failures.length} of ${r.entriesTested} files could not be read. Rescue extraction can still save the rest.</p>
        <div class="d-list">${r.failures.map((f) => `<div class="d-list-item"><div class="li-title">${iconSvg("i-warn", "sm")} ${esc(f.entry)}</div><div class="li-sub">${esc(f.error)}</div></div>`).join("")}</div>`,
      buttons: [
        { label: "Try repair", kind: "soft", action: (c) => { c(); openRepairDialog(); } },
        { label: "Rescue extract", kind: "soft", action: (c) => { c(); openExtractDialog(); } },
        { label: "Close", kind: "primary" },
      ],
    });
  } catch (e) { errorDialog("Test failed", String(e?.message || e)); }
}
function openInfoDialog() {
  if (!state.archive) return;
  const a = state.archive;
  const files = a.entries.filter((e) => !e.is_dir);
  const ratio = a.total_size ? Math.round((1 - a.total_packed / a.total_size) * 100) : 0;
  const encrypted = a.entries.some((e) => e.encrypted);
  Dialog.open({
    title: "Archive info", icon: "i-info", width: "wide",
    body: `<table class="kv">
      <tr><td>Name</td><td>${esc(a.name)}</td></tr>
      <tr><td>Location</td><td class="mono">${esc(a.path)}</td></tr>
      <tr><td>Format</td><td>${esc(a.format || "—")}</td></tr>
      <tr><td>Files</td><td>${files.length}</td></tr>
      <tr><td>Folders</td><td>${a.entries.filter((e) => e.is_dir).length}</td></tr>
      <tr><td>Original size</td><td>${fmtSize(a.total_size)}</td></tr>
      <tr><td>Packed size</td><td>${fmtSize(a.total_packed)} (${ratio}% saved)</td></tr>
      <tr><td>Password</td><td>${encrypted ? "Some files are encrypted" : "None"}</td></tr>
      <tr><td>Comment</td><td>${a.comment ? esc(a.comment) : "None"}</td></tr>
    </table>`,
    buttons: [
      { label: "Export file list", kind: "soft", action: (c) => { c(); openExportDialog(); } },
      { label: "Edit comment", kind: "soft", action: (c) => { c(); openCommentDialog(); } },
      { label: "Close", kind: "primary" },
    ],
  });
}
async function deleteSelected() {
  if (!state.archive || !state.selection.size) return;
  const files = visibleFilesRecursive(Array.from(state.selection));
  const ok = await confirmDialog({
    title: "Delete from archive?",
    body: `<strong>${files.length} file${files.length === 1 ? "" : "s"}</strong> will be removed from <strong>${esc(state.archive.name)}</strong>. The archive is rewritten without them. This cannot be undone.`,
    confirmLabel: "Delete", destructive: true,
  });
  if (!ok) return;
  try {
    await call("delete_entries", { path: state.archive.path, entries: files, password: state.password });
    state.selection.clear();
    await openArchive(state.archive.path, state.password);
    render();
    toast("Entries deleted", "ok");
  } catch (e) { errorDialog("Delete failed", String(e?.message || e)); }
}

/* ---------------- Convert / Repair ---------------- */
function openConvertDialog() {
  if (!state.archive) { toast("Open an archive first", "info"); return; }
  Dialog.open({
    title: "Convert format", icon: "i-convert", width: "wide",
    body: `<p>Convert <strong>${esc(state.archive.name)}</strong> to another format. The original stays untouched.</p>
      <div class="field"><label class="f-label">New format</label>
        <div class="radio-row" id="cv-format">
          <button class="radio-pill on" data-f="7z">7z (smaller)</button>
          <button class="radio-pill" data-f="zip">ZIP (opens anywhere)</button>
          <button class="radio-pill" data-f="rar">RAR (uses your Rar)</button>
        </div>
        <div class="f-hint">RAR creation uses RARLAB's Rar on your PC. ZipRAR never bundles it.</div></div>
      <div class="field"><label class="f-label">Save as</label>
        <div class="input-row"><input class="text-input" id="cv-out"><button class="btn soft small" id="cv-browse">Browse…</button></div></div>`,
    buttons: [
      { label: "Cancel", kind: "soft" },
      { label: "Convert", kind: "primary", action: async (c, card) => {
          const fmt = card.querySelector("#cv-format .on")?.dataset.f || "7z";
          const outPath = card.querySelector("#cv-out").value.trim();
          if (!outPath) { toast("Choose where to save the converted archive", "error"); return; }
          if (fmt === "rar") {
            const ok = await ensureRarTool(() => {
              $$("#cv-format .radio-pill", card).forEach((x) => x.classList.toggle("on", x.dataset.f === "zip"));
              card.querySelector("#cv-out").value = state.archive.path.replace(/\.[^.\\\/]+$/, "") + ".zip";
            });
            if (!ok) return;
          }
          c();
          const label = `Converting to ${fmt.toUpperCase()}`;
          try {
            const jobId = await call("convert_archive", { path: state.archive.path, outFormat: fmt, outPath, password: state.password });
            trackJob(jobId, "convert", label);
            openProgressDialog(jobId);
          } catch (e) { errorDialog("Convert failed", String(e?.message || e)); }
        } },
    ],
    onOpen: (card) => {
      const sync = () => {
        const fmt = card.querySelector("#cv-format .on")?.dataset.f || "7z";
        card.querySelector("#cv-out").value = state.archive.path.replace(/\.[^.\\/]+$/, "") + "." + fmt;
      };
      $$("#cv-format .radio-pill", card).forEach((b) => b.onclick = () => { $$("#cv-format .radio-pill", card).forEach((x) => x.classList.remove("on")); b.classList.add("on"); sync(); });
      card.querySelector("#cv-browse").onclick = async () => {
        const picked = await call("pick_files", { multiple: false, directory: true });
        if (picked?.length) { const fmt = card.querySelector("#cv-format .on")?.dataset.f || "7z"; card.querySelector("#cv-out").value = picked[0] + "\\" + state.archive.name.replace(/\.[^.]+$/, "") + "." + fmt; }
      };
      sync();
    },
  });
}
function openRepairDialog() {
  if (!state.archive) { toast("Open an archive first", "info"); return; }
  Dialog.open({
    title: "Repair archive", icon: "i-wrench", width: "wide",
    body: `<p>Repair scans <strong>${esc(state.archive.name)}</strong> for readable files and writes them into a new, healthy archive. The damaged original is not changed.</p>
      <div class="field"><label class="f-label">Save repaired archive as</label>
        <div class="input-row"><input class="text-input" id="rp-out" value="${esc(state.archive.path.replace(/\.[^.\\/]+$/, "") + "-repaired" + (state.archive.path.match(/\.[^.\\/]+$/)?.[0] || ".zip"))}">
        <button class="btn soft small" id="rp-browse">Browse…</button></div></div>
      <div id="rp-result"></div>`,
    buttons: [
      { label: "Close", kind: "soft" },
      { label: "Repair", kind: "primary", action: async (c, card) => {
          const outPath = card.querySelector("#rp-out").value.trim();
          if (!outPath) { toast("Choose where to save the repaired archive", "error"); return; }
          const btn = card.querySelector(".btn.primary");
          btn.disabled = true; btn.textContent = "Repairing…";
          try {
            const r = await call("repair_archive", { path: state.archive.path, outPath });
            card.querySelector("#rp-result").innerHTML = `<div class="info-box">${iconSvg("i-check")}<span>Recovered <strong>${r.recovered} of ${r.total}</strong> files into <span class="mono">${esc(outPath)}</span>.</span></div>`;
            btn.textContent = "Repair again"; btn.disabled = false;
            toast("Repair finished", "ok", "Open repaired", () => { c(); openArchive(outPath); });
          } catch (e) { btn.disabled = false; btn.textContent = "Repair"; errorDialog("Repair failed", String(e?.message || e)); }
        } },
    ],
    onOpen: (card) => {
      card.querySelector("#rp-browse").onclick = async () => {
        const picked = await call("pick_files", { multiple: false, directory: true });
        if (picked?.length) card.querySelector("#rp-out").value = picked[0] + "\\" + state.archive.name.replace(/\.[^.]+$/, "") + "-repaired.zip";
      };
    },
  });
}

/* ---------------- Comment ---------------- */
async function openCommentDialog() {
  if (!state.archive) { toast("Open an archive first", "info"); return; }
  let current = state.archive.comment || "";
  try {
    const r = await call("get_comment", { path: state.archive.path });
    current = typeof r === "string" ? r : (r?.comment ?? current);
  } catch { /* fall back to loaded comment */ }
  Dialog.open({
    title: "Archive comment", icon: "i-comment", width: "wide",
    body: `<p>A comment is stored inside <strong>${esc(state.archive.name)}</strong> and shown to anyone who opens it.</p>
      <div class="field"><label class="f-label">Comment</label>
      <textarea class="textarea-input" id="cm-text" placeholder="No comment yet">${esc(current)}</textarea></div>`,
    buttons: [
      { label: "Cancel", kind: "soft" },
      { label: "Save comment", kind: "primary", action: async (c, card) => {
          const comment = card.querySelector("#cm-text").value;
          try {
            await call("set_comment", { path: state.archive.path, comment });
            state.archive.comment = comment;
            c(); toast("Comment saved", "ok");
          } catch (e) { errorDialog("Could not save comment", String(e?.message || e)); }
        } },
    ],
  });
}

/* ---------------- Export file list ---------------- */
function openExportDialog() {
  if (!state.archive) { toast("Open an archive first", "info"); return; }
  Dialog.open({
    title: "Export file list", icon: "i-download",
    body: `<p>Save a list of every file in <strong>${esc(state.archive.name)}</strong>.</p>
      <div class="field"><label class="f-label">Format</label>
        <div class="radio-row" id="ex-format">
          <button class="radio-pill on" data-f="csv">CSV (spreadsheet)</button>
          <button class="radio-pill" data-f="text">Plain text</button>
        </div></div>`,
    buttons: [
      { label: "Cancel", kind: "soft" },
      { label: "Export", kind: "primary", action: async (c, card) => {
          const format = card.querySelector("#ex-format .on")?.dataset.f || "csv";
          try {
            const content = await call("export_file_list", { path: state.archive.path, format });
            await call("save_text_file", { suggestedName: state.archive.name.replace(/\.[^.]+$/, "") + "-files." + (format === "csv" ? "csv" : "txt"), content });
            c(); toast("File list exported", "ok");
          } catch (e) { errorDialog("Export failed", String(e?.message || e)); }
        } },
    ],
    onOpen: (card) => $$("#ex-format .radio-pill", card).forEach((b) => b.onclick = () => { $$("#ex-format .radio-pill", card).forEach((x) => x.classList.remove("on")); b.classList.add("on"); }),
  });
}


/* ---------------- Checksum ---------------- */
function openChecksumDialog() {
  const a = state.archive;
  Dialog.open({
    title: "Checksum tools", icon: "i-hash", width: "wide",
    body: `
      <div class="d-section"><h4>Compute a checksum</h4>
        <div class="field"><label class="f-label">File</label>
          <div class="input-row"><input class="text-input" id="cs-path" value="${esc(a ? a.path : "")}" placeholder="Pick a file">
          <button class="btn soft small" id="cs-browse">Browse…</button></div></div>
        <div class="field"><label class="f-label">Algorithm</label>
          <div class="radio-row" id="cs-algo">
            <button class="radio-pill on" data-a="sha256">SHA-256</button>
            <button class="radio-pill" data-a="sha1">SHA-1</button>
            <button class="radio-pill" data-a="md5">MD5</button>
            <button class="radio-pill" data-a="crc32">CRC32</button>
          </div></div>
        <div id="cs-result"></div>
      </div>
      <div class="d-section"><h4>Verify a checksum file</h4>
        <p class="small muted">Pick a .sha256 / .md5 file and Archiver checks every file it lists.</p>
        <button class="btn soft small" id="cs-verify">Choose checksum file…</button>
        <div id="cs-verify-result"></div>
      </div>`,
    buttons: [
      { label: "Close", kind: "soft" },
      { label: "Compute", kind: "primary", action: async (c, card) => {
          const path = card.querySelector("#cs-path").value.trim();
          if (!path) { toast("Pick a file first", "error"); return; }
          const algo = card.querySelector("#cs-algo .on")?.dataset.a || "sha256";
          const out = card.querySelector("#cs-result");
          out.innerHTML = `<p class="muted small">Computing…</p>`;
          try {
            const hex = await call("checksum", { path, algo });
            out.innerHTML = `<div class="info-box">${iconSvg("i-hash")}<span><strong>${esc(algo.toUpperCase())}</strong><br><span class="mono">${esc(hex)}</span><br><button class="btn soft small" id="cs-copy" style="margin-top:6px">Copy</button></span></div>`;
            out.querySelector("#cs-copy").onclick = () => { navigator.clipboard?.writeText(hex); toast("Checksum copied", "ok"); };
          } catch (e) { out.innerHTML = `<div class="warn-box">${iconSvg("i-warn")}<span>${esc(String(e?.message || e))}</span></div>`; }
        } },
    ],
    onOpen: (card) => {
      $$("#cs-algo .radio-pill", card).forEach((b) => b.onclick = () => { $$("#cs-algo .radio-pill", card).forEach((x) => x.classList.remove("on")); b.classList.add("on"); });
      card.querySelector("#cs-browse").onclick = async () => {
        const picked = await call("pick_files", { multiple: false, directory: false });
        if (picked?.length) card.querySelector("#cs-path").value = picked[0];
      };
      card.querySelector("#cs-verify").onclick = async () => {
        const picked = await call("pick_files", { multiple: false, directory: false });
        if (!picked?.length) return;
        const out = card.querySelector("#cs-verify-result");
        out.innerHTML = `<p class="muted small">Verifying…</p>`;
        try {
          const results = await call("verify_checksum_file", { path: picked[0] });
          out.innerHTML = `<div class="d-list">${results.map((r) => `<div class="d-list-item"><div class="li-title">${r.ok ? iconSvg("i-check", "sm") : iconSvg("i-warn", "sm")} ${esc(r.file)} <span class="tag ${r.ok ? "keeper" : "bad"}">${r.ok ? "Match" : "Mismatch"}</span></div>${r.ok ? "" : `<div class="li-sub">Expected <span class="mono">${esc(r.expected)}</span><br>Actual <span class="mono">${esc(r.actual)}</span></div>`}</div>`).join("")}</div>`;
        } catch (e) { errorDialog("Verification failed", String(e?.message || e)); }
      };
    },
  });
}


/* ---------------- Search in archives ---------------- */
function openSearchDialog() {
  Dialog.open({
    title: "Search in archives", icon: "i-search", width: "wide",
    body: `
      <div class="field"><label class="f-label">File name contains</label>
        <input class="text-input" id="sr-query" placeholder="e.g. slot1, photo, .sav"></div>
      <div class="field"><label class="f-label">Look in</label>
        <div class="radio-row" id="sr-scope">
          <button class="radio-pill on" data-s="recent">Recent archives</button>
          <button class="radio-pill" data-s="folder">A folder…</button>
        </div>
        <div class="input-row" id="sr-folder-row" hidden style="margin-top:8px"><input class="text-input" id="sr-folder" placeholder="Folder with archives">
        <button class="btn soft small" id="sr-browse">Browse…</button></div></div>
      <div id="sr-results"></div>`,
    buttons: [
      { label: "Close", kind: "soft" },
      { label: "Search", kind: "primary", action: async (c, card) => {
          const query = card.querySelector("#sr-query").value.trim();
          if (!query) { toast("Type something to search for", "error"); return; }
          const scope = card.querySelector("#sr-scope .on")?.dataset.s || "recent";
          const folder = card.querySelector("#sr-folder").value.trim();
          const out = card.querySelector("#sr-results");
          out.innerHTML = `<p class="muted small">Searching…</p>`;
          try {
            const hits = await call("search_archives", { query, scope, folder });
            if (!hits.length) { out.innerHTML = `<div class="info-box">${iconSvg("i-search")}<span>No matches for “${esc(query)}”.</span></div>`; return; }
            out.innerHTML = `<p class="small muted">${hits.length} match${hits.length === 1 ? "" : "es"}</p><div class="d-list">${hits.map((h, i) => `<div class="d-list-item"><div class="li-title">${iconSvg("i-file", "sm")} ${esc(h.entry)}</div><div class="li-sub">in ${esc(baseName(h.archive))} <button class="btn soft small" data-open-hit="${i}" style="margin-left:6px">Open archive</button></div></div>`).join("")}</div>`;
            $$("[data-open-hit]", out).forEach((b) => b.onclick = () => { c(); openArchive(hits[Number(b.dataset.openHit)].archive); });
          } catch (e) { errorDialog("Search failed", String(e?.message || e)); }
        } },
    ],
    onOpen: (card) => {
      $$("#sr-scope .radio-pill", card).forEach((b) => b.onclick = () => {
        $$("#sr-scope .radio-pill", card).forEach((x) => x.classList.remove("on")); b.classList.add("on");
        card.querySelector("#sr-folder-row").hidden = b.dataset.s !== "folder";
      });
      card.querySelector("#sr-browse").onclick = async () => {
        const picked = await call("pick_files", { multiple: false, directory: true });
        if (picked?.length) card.querySelector("#sr-folder").value = picked[0];
      };
      card.querySelector("#sr-query").addEventListener("keydown", (e) => { if (e.key === "Enter") card.querySelector(".btn.primary").click(); });
    },
  });
}


/* ---------------- Benchmark ---------------- */
async function openBenchmarkDialog() {
  const entry = Dialog.open({
    title: "Benchmark", icon: "i-zap",
    body: `<p>Measuring how fast this computer compresses and decompresses…</p><div class="progress big"><div style="width:45%"></div></div>`,
    buttons: [{ label: "Close", kind: "soft" }],
  });
  try {
    const r = await call("benchmark", {});
    if (entry.closed) return;
    entry.card.querySelector(".dialog-body").innerHTML = `
      <table class="kv">
        <tr><td>Compression speed</td><td>${Math.round(r.compressMbps)} MB/s</td></tr>
        <tr><td>Decompression speed</td><td>${Math.round(r.decompressMbps)} MB/s</td></tr>
      </table>
      <p class="small muted">Higher is faster. “Ultra” level trades some of this speed for smaller archives; “Fast” keeps most of it.</p>`;
    const again = document.createElement("button");
    again.className = "btn primary"; again.textContent = "Run again";
    again.onclick = () => { entry.close(); openBenchmarkDialog(); };
    entry.card.querySelector(".dialog-actions").appendChild(again);
  } catch (e) { if (!entry.closed) { entry.close(); errorDialog("Benchmark failed", String(e?.message || e)); } }
}

/* ---------------- Dupe scan ---------------- */
async function startDupeScan() {
  const picked = await call("pick_files", { multiple: true, directory: true });
  if (!picked?.length) return;
  const label = "Scanning for duplicates";
  try {
    const jobId = await call("dupe_scan", { paths: picked });
    trackJob(jobId, "dupe", label);
    openProgressDialog(jobId);
  } catch (e) { errorDialog("Dupe scan could not start", String(e?.message || e)); }
}

function openDupeDialog(report) {
  const r = report || {};
  const groups = r.groups || [];
  const reclaim = groups.reduce((acc, g) => acc + (g.files.length - 1) * (g.files[0]?.size || 0), 0);
  const groupHtml = groups.length ? groups.map((g) => `
    <div class="d-list-item">
      <div class="li-title">${iconSvg("i-dupe", "sm")} ${esc(g.name)} <span class="tag">${g.files.length} copies · ${fmtSize(g.files[0]?.size)}</span></div>
      <div class="li-sub">Same name and same content (SHA-256 <span class="mono">${esc(g.hash)}</span>). Keeper stays as <strong>${esc(g.cleanName || g.name)}</strong>; the rest are safe to remove.</div>
      ${g.files.map((f) => `<div class="dupe-file">${f.path === g.keeper ? `<span class="tag keeper">Keep</span>` : `<span class="tag bad">Remove</span>`}<span class="df-path" title="${esc(f.path)}">${esc(f.path)}</span><span>${esc(fmtDate(f.modified))}</span></div>`).join("")}
    </div>`).join("") : `<div class="d-list-item">No true duplicates found.</div>`;
  const snd = (r.sameNameDifferent || []).length ? `
    <div class="d-section"><h4>Same name, different content — NOT duplicates</h4>
    <p class="small muted">These only share a name. Their contents differ, so they are never grouped for removal.</p>
    <div class="d-list">${r.sameNameDifferent.map((g) => `<div class="d-list-item"><div class="li-title">${esc(g.name)} <span class="tag review">Keep both</span></div>${g.files.map((f) => `<div class="dupe-file"><span class="df-path" title="${esc(f.path)}">${esc(f.path)}</span><span>${fmtSize(f.size)} · ${esc(fmtDate(f.modified))}</span></div>`).join("")}</div>`).join("")}</div></div>` : "";
  const scd = (r.sameContentDifferentName || []).length ? `
    <div class="d-section"><h4>Same content, different names</h4>
    <p class="small muted">Identical contents under different names. Review before removing — the name may matter.</p>
    <div class="d-list">${r.sameContentDifferentName.map((g) => `<div class="d-list-item"><div class="li-title">${iconSvg("i-copy", "sm")} SHA-256 <span class="mono">${esc(g.hash)}</span></div>${g.files.map((f) => `<div class="dupe-file"><span class="df-path" title="${esc(f.path)}">${esc(f.path)}</span><span>${fmtSize(f.size)}</span></div>`).join("")}</div>`).join("")}</div></div>` : "";
  const sim = (r.similarPhotos || []).length ? `
    <div class="d-section"><h4>Similar photos — review only</h4>
    <p class="small muted">These look alike but are not identical. Archiver never deletes similar photos automatically.</p>
    <div class="d-list">${r.similarPhotos.map((s) => `<div class="d-list-item"><div class="li-title">${iconSvg("i-image", "sm")} ${Math.round(s.similarity * 100)}% similar <span class="tag review">Review only</span></div><div class="li-sub"><span class="mono">${esc(s.a)}</span><br><span class="mono">${esc(s.b)}</span></div></div>`).join("")}</div></div>` : "";
  Dialog.open({
    title: "Duplicate scan results", icon: "i-dupe", width: "xwide",
    body: `<p>Found <strong>${groups.length} duplicate group${groups.length === 1 ? "" : "s"}</strong>. Removing the extra copies frees about <strong>${fmtSize(reclaim)}</strong>.</p>
      <div class="d-list">${groupHtml}</div>${snd}${scd}${sim}`,
    buttons: [
      { label: "Close", kind: "soft" },
      { label: "Remove extra copies", kind: "destructive", action: async (c) => {
          const ok = await confirmDialog({ title: "Remove extra copies?", body: `Only files marked <strong>Remove</strong> above (same name AND same content) will be deleted. Keepers, same-name-different files, and similar photos are untouched.`, confirmLabel: "Remove them", destructive: true });
          if (!ok) return;
          const removePaths = groups.flatMap((g) => g.files.filter((f) => f.path !== g.keeper).map((f) => f.path));
          try {
            const res = await call("dupe_delete", { paths: removePaths });
            c();
            if (res?.failed?.length) toast(`Removed ${res.deleted}; ${res.failed.length} could not be removed`, "error");
            else toast("Extra copies removed", "ok");
          } catch (e) { errorDialog("Remove failed", String(e?.message || e)); }
        } },
    ],
  });
}

/* ---------------- Game Pack ---------------- */
function openGamePackDialog() {
  let saveDirs = [];
  Dialog.open({
    title: "Game Pack", icon: "i-game", width: "wide",
    body: `
      <div class="tabs" id="gp-tabs">
        <button class="tab-btn on" data-tab="create">Create a pack</button>
        <button class="tab-btn" data-tab="restore">Restore a pack</button>
      </div>
      <div class="tab-page on" data-page="create">
        <p class="small muted">Pack a game together with its save folders into one verified archive — ready to move, back up, or send.</p>
        <div class="field"><label class="f-label">Game folder</label>
          <div class="input-row"><input class="text-input" id="gp-game" placeholder="Pick the game's folder"><button class="btn soft small" id="gp-game-browse">Browse…</button></div></div>
        <div class="field"><label class="f-label">Save folders</label>
          <div class="src-list" id="gp-saves"></div>
          <button class="btn soft small" id="gp-save-add">Add save folder…</button>
          <div class="f-hint">Tip: saves often hide in Documents, AppData, or the game's own folder.</div></div>
        <div class="field"><label class="f-label">Save pack as</label>
          <input class="text-input" id="gp-out"></div>
        <div class="field"><label class="f-label">Compression</label>
          <div class="range-row"><input type="range" id="gp-level" min="0" max="7" value="6"><span class="range-val" id="gp-level-val"></span></div></div>
        <div class="field"><label class="f-label">Password (optional)</label>
          <input class="text-input" id="gp-pw" type="password" autocomplete="new-password"></div>
      </div>
      <div class="tab-page" data-page="restore">
        <p class="small muted">Restore puts the game and its saves back where they belong. Existing saves are backed up first.</p>
        <div class="field"><label class="f-label">Game pack</label>
          <div class="input-row"><input class="text-input" id="gp-pack" placeholder="Pick a .zip / .7z game pack"><button class="btn soft small" id="gp-pack-browse">Browse…</button></div></div>
        <div class="field"><label class="f-label">Restore game to</label>
          <div class="input-row"><input class="text-input" id="gp-restore-game" placeholder="Game folder"><button class="btn soft small" id="gp-rg-browse">Browse…</button></div></div>
        <div class="field"><label class="f-label">Restore saves to</label>
          <div class="input-row"><input class="text-input" id="gp-restore-saves" placeholder="Save root folder"><button class="btn soft small" id="gp-rs-browse">Browse…</button></div></div>
      </div>`,
    buttons: [
      { label: "Cancel", kind: "soft" },
      { label: "Create pack", kind: "primary", id: "gp-go", action: async (c, card) => {
          const mode = card.querySelector("#gp-tabs .on").dataset.tab;
          if (mode === "create") {
            const gameDir = card.querySelector("#gp-game").value.trim();
            const out = card.querySelector("#gp-out").value.trim();
            if (!gameDir || !out) { toast("Pick a game folder and a pack name", "error"); return; }
            c();
            const label = `Packing ${baseName(gameDir)}`;
            try {
              const jobId = await call("game_pack_create", { gameDir, saveDirs, out, level: Number(card.querySelector("#gp-level").value), password: card.querySelector("#gp-pw").value });
              trackJob(jobId, "gamepack", label);
              openProgressDialog(jobId);
            } catch (e) { errorDialog("Game Pack failed", String(e?.message || e)); }
          } else {
            const pack = card.querySelector("#gp-pack").value.trim();
            const gameDir = card.querySelector("#gp-restore-game").value.trim();
            const saveRoot = card.querySelector("#gp-restore-saves").value.trim();
            if (!pack || !gameDir || !saveRoot) { toast("Fill in the pack, game folder, and save folder", "error"); return; }
            const ok = await confirmDialog({ title: "Restore this pack?", body: `The game will be restored to <strong>${esc(gameDir)}</strong> and saves to <strong>${esc(saveRoot)}</strong>. Current saves there are backed up first.`, confirmLabel: "Restore" });
            if (!ok) return;
            c();
            const label = `Restoring ${baseName(pack)}`;
            try {
              const jobId = await call("game_pack_restore", { pack, gameDir, saveRoot });
              trackJob(jobId, "gamepack", label);
              openProgressDialog(jobId);
            } catch (e) { errorDialog("Restore failed", String(e?.message || e)); }
          }
        } },
    ],
    onOpen: (card) => {
      const renderSaves = () => {
        card.querySelector("#gp-saves").innerHTML = saveDirs.length
          ? saveDirs.map((p, i) => `<div class="src-item">${iconSvg("i-folder")}<span class="sp" title="${esc(p)}">${esc(p)}</span><button class="icon-btn sm" data-rm="${i}">${iconSvg("i-x", "sm")}</button></div>`).join("")
          : `<div class="src-item muted">No save folders yet.</div>`;
        $$("#gp-saves [data-rm]", card).forEach((b) => b.onclick = () => { saveDirs.splice(Number(b.dataset.rm), 1); renderSaves(); });
      };
      renderSaves();
      const levelEl = card.querySelector("#gp-level");
      const showLevel = () => card.querySelector("#gp-level-val").textContent = LEVELS[Number(levelEl.value)];
      levelEl.oninput = showLevel; showLevel();
      $$("#gp-tabs .tab-btn", card).forEach((b) => b.onclick = () => {
        $$("#gp-tabs .tab-btn", card).forEach((x) => x.classList.remove("on")); b.classList.add("on");
        $$(".tab-page", card).forEach((p) => p.classList.toggle("on", p.dataset.page === b.dataset.tab));
        card.querySelector('[data-btn-id="gp-go"]').textContent = b.dataset.tab === "create" ? "Create pack" : "Restore pack";
      });
      const pickInto = (inputSel, directory) => async () => {
        const picked = await call("pick_files", { multiple: false, directory });
        if (picked?.length) card.querySelector(inputSel).value = picked[0];
        return picked;
      };
      card.querySelector("#gp-game-browse").onclick = async () => {
        const picked = await pickInto("#gp-game", true)();
        if (picked?.length) card.querySelector("#gp-out").value = `C:\\Users\\Carl\\Backups\\${baseName(picked[0])}-pack_${todayStamp()}.7z`;
      };
      card.querySelector("#gp-save-add").onclick = async () => {
        const picked = await call("pick_files", { multiple: true, directory: true });
        if (picked?.length) { saveDirs.push(...picked); renderSaves(); }
      };
      card.querySelector("#gp-pack-browse").onclick = pickInto("#gp-pack", false);
      card.querySelector("#gp-rg-browse").onclick = pickInto("#gp-restore-game", true);
      card.querySelector("#gp-rs-browse").onclick = pickInto("#gp-restore-saves", true, "C:\\Users\\Carl\\Documents\\Starfall");
    },
  });
}

/* ---------------- Send to phone ---------------- */
async function openPhoneDialog() {
  const paths = state.archive ? [state.archive.path] : [];
  const entry = Dialog.open({
    title: "Send to phone", icon: "i-phone",
    body: `<p>Starting a small local server on this computer…</p>`,
    buttons: [{ label: "Stop & close", kind: "destructive", action: async (c) => { try { await call("send_to_phone_stop", {}); } catch {} c(); } }],
    onClose: () => { call("send_to_phone_stop", {}).catch(() => {}); },
  });
  try {
    const r = await call("send_to_phone_start", { paths });
    if (entry.closed) return;
    entry.card.querySelector(".dialog-body").innerHTML = `
      <div class="qr-box">
        <div class="qr-img">${r.qrSvg || ""}</div>
        <p class="small muted" style="text-align:center">Scan with your phone camera (same Wi-Fi),<br>or type this address in the phone browser:</p>
        <div class="qr-url">${esc(r.url)}</div>
        <p class="small muted">${paths.length ? `Sharing <strong>${esc(baseName(paths[0]))}</strong>.` : "Pick files on the page to share."} The link stops working when you close this dialog.</p>
      </div>`;
  } catch (e) {
    if (!entry.closed) entry.card.querySelector(".dialog-body").innerHTML = `<div class="warn-box">${iconSvg("i-warn")}<span>${esc(String(e?.message || e))}</span></div>`;
  }
}


/* ---------------- Backup scheduler ---------------- */
async function openSchedulerDialog() {
  let schedules = [];
  try {
    schedules = await call("schedules_list", {});
  } catch { schedules = []; }
  const renderList = (card) => {
    card.querySelector("#sc-list").innerHTML = schedules.length
      ? schedules.map((s) => `<div class="d-list-item"><div class="li-title">${iconSvg("i-calendar", "sm")} ${esc(s.name)} <button class="btn destructive small" data-del="${esc(s.id)}" style="margin-left:auto">Remove</button></div><div class="li-sub"><span class="mono">${esc(s.folder)}</span> → <span class="mono">${esc(s.out)}</span><br>Schedule: <span class="mono">${esc(s.cron)}</span></div></div>`).join("")
      : `<div class="d-list-item muted">No scheduled backups yet.</div>`;
    $$("#sc-list [data-del]", card).forEach((b) => b.onclick = async () => {
      const ok = await confirmDialog({ title: "Remove this schedule?", body: "The backup will no longer run automatically. Existing archives stay.", confirmLabel: "Remove", destructive: true });
      if (!ok) return;
      try {
        await call("schedule_remove", { id: b.dataset.del });
        schedules = schedules.filter((s) => s.id !== b.dataset.del);
        renderList(card); toast("Schedule removed", "ok");
      } catch (e) { errorDialog("Could not remove schedule", String(e?.message || e)); }
    });
  };
  Dialog.open({
    title: "Backup scheduler", icon: "i-calendar", width: "wide",
    body: `
      <div class="d-section"><h4>Your schedules</h4><div class="d-list" id="sc-list"></div></div>
      <div class="d-section"><h4>New schedule</h4>
        <div class="field"><label class="f-label">Name</label><input class="text-input" id="sc-name" placeholder="e.g. School documents — weekly"></div>
        <div class="field"><label class="f-label">Folder to back up</label>
          <div class="input-row"><input class="text-input" id="sc-folder"><button class="btn soft small" id="sc-folder-browse">Browse…</button></div></div>
        <div class="field"><label class="f-label">Save archive as</label><input class="text-input" id="sc-out" placeholder="D:\\Backups\\backup.7z"></div>
        <div class="field"><label class="f-label">When</label>
          <div class="radio-row" id="sc-when">
            <button class="radio-pill on" data-cron="0 21 * * *">Every night 9 PM</button>
            <button class="radio-pill" data-cron="0 21 * * 0">Sundays 9 PM</button>
            <button class="radio-pill" data-cron="0 12 * * 6">Saturdays noon</button>
          </div></div>
      </div>`,
    buttons: [
      { label: "Close", kind: "soft" },
      { label: "Add schedule", kind: "primary", action: async (c, card) => {
          const name = card.querySelector("#sc-name").value.trim();
          const folder = card.querySelector("#sc-folder").value.trim();
          const out = card.querySelector("#sc-out").value.trim();
          const cron = card.querySelector("#sc-when .on")?.dataset.cron || "0 21 * * *";
          if (!name || !folder || !out) { toast("Fill in name, folder, and output", "error"); return; }
          try {
            const created = await call("schedule_create", { name, folder, out, cron });
            schedules.push(created?.id ? created : { id: "s" + Date.now(), name, folder, out, cron });
            renderList(card);
            card.querySelector("#sc-name").value = ""; card.querySelector("#sc-folder").value = ""; card.querySelector("#sc-out").value = "";
            toast("Schedule added", "ok");
          } catch (e) { errorDialog("Could not add schedule", String(e?.message || e)); }
        } },
    ],
    onOpen: (card) => {
      renderList(card);
      $$("#sc-when .radio-pill", card).forEach((b) => b.onclick = () => { $$("#sc-when .radio-pill", card).forEach((x) => x.classList.remove("on")); b.classList.add("on"); });
      card.querySelector("#sc-folder-browse").onclick = async () => {
        const picked = await call("pick_files", { multiple: false, directory: true });
        if (picked?.length) { card.querySelector("#sc-folder").value = picked[0]; card.querySelector("#sc-out").value = `D:\\Backups\\${baseName(picked[0])}-backup.7z`; }
      };
    },
  });
}

/* ---------------- Mount / Defender ---------------- */
async function mountAsFolder() {
  if (!state.archive) { toast("Open an archive first", "info"); return; }
  try {
    const r = await call("mount_folder", { path: state.archive.path, password: state.password });
    Dialog.open({
      title: "Opened as a folder", icon: "i-folder",
      body: `<p><strong>${esc(state.archive.name)}</strong> is available as a temporary folder. Files you open from there are copies — changes are not written back into the archive.</p><p class="mono">${esc(r.mountPath)}</p>`,
      buttons: [
        { label: "Close", kind: "soft" },
        { label: "Open in Explorer", kind: "primary", action: async (c) => { try { await call("reveal_path", { path: r.mountPath }); } catch (e) { toast(String(e?.message || e), "error"); } c(); } },
      ],
    });
  } catch (e) { errorDialog("Could not open as folder", String(e?.message || e)); }
}
async function defenderScan() {
  const path = state.archive?.path;
  if (!path) { toast("Open an archive first", "info"); return; }
  toast("Scanning with antivirus…", "info");
  try {
    const r = await call("defender_scan", { path });
    if (r.ok) infoDialog("Scan clean", `<p>${esc(r.message || "No threats found.")}</p><p class="small muted">Scanned <span class="mono">${esc(path)}</span> with Windows Defender / ClamAV.</p>`, "i-shield");
    else errorDialog("Scan found a problem", r.message || "The antivirus reported a threat in this archive.");
  } catch (e) { errorDialog("Scan failed", String(e?.message || e)); }
}

/* ---------------- Settings ---------------- */
function openSettingsDialog() {
  const s = state.settings;
  const sw = (id, label, hint, on) => `<div class="switch-row"><span class="sw-text">${label}${hint ? `<small>${hint}</small>` : ""}</span><label class="switch"><input type="checkbox" id="${id}" ${on ? "checked" : ""}><span class="track"></span></label></div>`;
  Dialog.open({
    title: "Settings", icon: "i-settings", width: "xwide",
    body: `
      <div class="tabs" id="st-tabs">
        <button class="tab-btn on" data-tab="general">General</button>
        <button class="tab-btn" data-tab="extraction">Extraction</button>
        <button class="tab-btn" data-tab="creation">Creation</button>
        <button class="tab-btn" data-tab="appearance">Appearance</button>
        <button class="tab-btn" data-tab="integration">Integration</button>
        <button class="tab-btn" data-tab="updates">Updates</button>
        <button class="tab-btn" data-tab="about">About</button>
      </div>
      <div class="tab-page on" data-page="general">
        ${sw("st-sidebar", "Show sidebar", "Recent archives, favorites, and quick actions.", s.sidebar)}
        <div class="field"><label class="f-label">Default extract folder</label>
          <div class="input-row"><input class="text-input" id="st-extractdest" value="${esc(s.extractDest)}" placeholder="Same folder as the archive"><button class="btn soft small" id="st-dest-browse">Browse…</button></div></div>
      </div>
      <div class="tab-page" data-page="extraction">
        ${sw("st-smart", "Smart extract", "Skip the extra folder when the archive has one root folder.", s.smartExtract)}
        ${sw("st-lowspace", "Low-space mode", "Extract file by file and shrink the archive as it goes, so extraction works even when free space is tight.", s.lowSpace)}
        ${sw("st-keepzip", "Keep the original archive in low-space mode", "Low-space mode removes extracted parts; this keeps an untouched copy.", s.keepZip)}
        ${sw("st-deletesrc", "Delete archive after extraction", "Off by default. The archive is permanently deleted after a successful extraction.", s.deleteSourceAfter)}
        <div class="field"><label class="f-label">When a file already exists</label>
          <div class="radio-row" id="st-conflict">
            <button class="radio-pill ${s.conflict === "ask" ? "on" : ""}" data-c="ask">Ask me</button>
            <button class="radio-pill ${s.conflict === "replace" ? "on" : ""}" data-c="replace">Replace</button>
            <button class="radio-pill ${s.conflict === "skip" ? "on" : ""}" data-c="skip">Skip</button>
            <button class="radio-pill ${s.conflict === "rename" ? "on" : ""}" data-c="rename">Keep both</button>
          </div></div>
      </div>
      <div class="tab-page" data-page="creation">
        <div class="field"><label class="f-label">Default format</label>
          <div class="radio-row" id="st-format">
            <button class="radio-pill ${s.format === "zip" ? "on" : ""}" data-f="zip">ZIP</button>
            <button class="radio-pill ${s.format === "7z" ? "on" : ""}" data-f="7z">7z</button>
            <button class="radio-pill ${s.format === "rar" ? "on" : ""}" data-f="rar">RAR</button>
          </div></div>
        <div class="field"><label class="f-label">Rar tool for RAR creation</label>
          <div class="input-row"><input class="text-input" id="st-rarpath" value="${esc(s.rarToolPath || "")}" placeholder="Auto-detect (WinRAR folder)"><button class="btn soft small" id="st-rar-browse">Browse…</button><button class="btn primary small" id="st-rar-install" hidden>Install Rar now</button></div>
          <div class="f-hint">RAR creation uses RARLAB's Rar on your PC. Rar is RARLAB's product (free 40-day trial, then a licence is required by RARLAB). ZipRAR itself is free and never bundles Rar — Install Rar now downloads the official installer from rarlab.com. <span id="st-rar-status">Checking…</span></div></div>
        <div class="field"><label class="f-label">Default compression level</label>
          <div class="range-row"><input type="range" id="st-level" min="0" max="7" value="${s.level}"><span class="range-val" id="st-level-val"></span></div></div>
        ${sw("st-verify", "Verify after creating", "Re-read the finished archive and check every file.", s.verifyAfterCreate)}
        ${sw("st-manifest", "Include SHA-256 manifest", "Store a fingerprint of every file so damage is detectable later.", s.manifest)}
      </div>
      <div class="tab-page" data-page="appearance">
        <div class="field"><label class="f-label">Theme</label>
          <div class="radio-row" id="st-theme">
            <button class="radio-pill ${s.theme === "auto" ? "on" : ""}" data-t="auto">Follow system</button>
            <button class="radio-pill ${s.theme === "light" ? "on" : ""}" data-t="light">Light</button>
            <button class="radio-pill ${s.theme === "dark" ? "on" : ""}" data-t="dark">Purple Dark</button>
          </div>
          <div class="f-hint">Applies immediately so you can see it. The sun/moon button in the title bar switches quickly too.</div></div>
        <div class="field"><label class="f-label">Default view</label>
          <div class="radio-row" id="st-view">
            <button class="radio-pill ${s.view === "table" ? "on" : ""}" data-v="table">Table</button>
            <button class="radio-pill ${s.view === "grid" ? "on" : ""}" data-v="grid">Thumbnails</button>
          </div></div>
      </div>
      <div class="tab-page" data-page="integration">
        ${sw("st-ctxmenu", "Explorer context menu", "Add “Extract here via ZipRAR”, “Extract to folder via ZipRAR” and “Add to archive via ZipRAR” to the right-click menu.", s.contextMenu)}
        ${sw("st-assoc", "Open archives with ZipRAR", "Offer ZipRAR as an app for .zip, .7z, .rar and friends.", s.fileAssociations)}
        <div class="field"><label class="f-label">Watch folder</label>
          <div class="input-row"><input class="text-input" id="st-watch" value="${esc(s.watchFolder)}" placeholder="Optional — new archives here appear in Recent"><button class="btn soft small" id="st-watch-browse">Browse…</button></div></div>
      </div>
      <div class="tab-page" data-page="updates">
        ${sw("st-autocheck", "Check for updates automatically", "ZipRAR checks quietly and prompts when an update is ready.", s.autoCheckUpdates)}
        ${sw("st-beta", "Beta channel", "Get new features early. Beta builds may have rough edges.", s.betaChannel)}
        <div style="margin-top:10px"><button class="btn soft small" id="st-check-now">Check for updates</button> <span class="small muted" id="st-check-result"></span></div>
      </div>
      <div class="tab-page" data-page="about">
        <table class="kv">
          <tr><td>App</td><td>ZipRAR by CJVFX</td></tr>
          <tr><td>Version</td><td id="st-version">—</td></tr>
          <tr><td>Made by</td><td>Carl Justine Dagohoy (CJVFX)</td></tr>
          <tr><td>Formats</td><td>ZIP, 7z, RAR, TAR, GZ, XZ, ZST and more</td></tr>
          <tr><td>Downloads</td><td id="st-downloads">—</td></tr>
        </table>
        <div style="margin-top:10px;display:flex;gap:7px;flex-wrap:wrap">
          <button class="btn soft small" id="st-about-whatsnew">What's new</button>
          <button class="btn soft small" id="st-about-report">Report a problem</button>
        </div>
      </div>`,
    buttons: [
      { label: "Cancel", kind: "soft", action: (c) => { applyTheme(); c(); } },
      { label: "Save settings", kind: "primary", action: async (c, card) => {
          const get = (id) => card.querySelector("#" + id).checked;
          state.settings = {
            ...state.settings,
            sidebar: get("st-sidebar"),
            extractDest: card.querySelector("#st-extractdest").value.trim(),
            smartExtract: get("st-smart"), lowSpace: get("st-lowspace"), keepZip: get("st-keepzip"),
            deleteSourceAfter: get("st-deletesrc"),
            conflict: card.querySelector("#st-conflict .on")?.dataset.c || "ask",
            format: card.querySelector("#st-format .on")?.dataset.f || "zip",
            level: Number(card.querySelector("#st-level").value),
            verifyAfterCreate: get("st-verify"), manifest: get("st-manifest"),
            theme: card.querySelector("#st-theme .on")?.dataset.t || "auto",
            view: card.querySelector("#st-view .on")?.dataset.v || "table",
            contextMenu: get("st-ctxmenu"), fileAssociations: get("st-assoc"),
            watchFolder: card.querySelector("#st-watch").value.trim(),
            autoCheckUpdates: get("st-autocheck"), betaChannel: get("st-beta"),
          };
          state.view = state.settings.view;
          await saveSettings();
          try { await call("set_rar_tool_path", { path: card.querySelector("#st-rarpath").value.trim() }); } catch { /* best effort */ }
          applyTheme(); render();
          c(); toast("Settings saved", "ok");
        } },
    ],
    onOpen: (card) => {
      $$("#st-tabs .tab-btn", card).forEach((b) => b.onclick = () => {
        $$("#st-tabs .tab-btn", card).forEach((x) => x.classList.remove("on")); b.classList.add("on");
        $$(".tab-page", card).forEach((p) => p.classList.toggle("on", p.dataset.page === b.dataset.tab));
      });
      const wire = (sel, fn) => $$(sel + " .radio-pill", card).forEach((b) => b.onclick = () => { $$(sel + " .radio-pill", card).forEach((x) => x.classList.remove("on")); b.classList.add("on"); fn && fn(b); });
      wire("#st-conflict"); wire("#st-format"); wire("#st-view");
      wire("#st-theme", (b) => { document.documentElement.dataset.theme = b.dataset.t; $("#theme-icon-use").setAttribute("href", (b.dataset.t === "dark" || (b.dataset.t === "auto" && window.matchMedia("(prefers-color-scheme: dark)").matches)) ? "#i-sun" : "#i-moon"); });
      const levelEl = card.querySelector("#st-level");
      const showLevel = () => card.querySelector("#st-level-val").textContent = LEVELS[Number(levelEl.value)];
      levelEl.oninput = showLevel; showLevel();
      const browseInto = (sel) => async () => {
        const picked = await call("pick_files", { multiple: false, directory: true });
        if (picked?.length) card.querySelector(sel).value = picked[0];
      };
      card.querySelector("#st-dest-browse").onclick = browseInto("#st-extractdest");
      card.querySelector("#st-watch-browse").onclick = browseInto("#st-watch");
      refreshRarStatus(card.querySelector("#st-rar-status")).then((st) => {
        if (st?.customPath) card.querySelector("#st-rarpath").value = st.customPath;
        card.querySelector("#st-rar-install").hidden = !!st?.found;
      });
      card.querySelector("#st-rar-install").onclick = async () => {
        const ok = await installRarNow();
        if (ok) {
          card.querySelector("#st-rar-install").hidden = true;
          refreshRarStatus(card.querySelector("#st-rar-status"));
        }
      };
      card.querySelector("#st-rar-browse").onclick = async () => {
        const picked = await call("pick_files", { multiple: false, directory: false });
        if (picked?.length) {
          card.querySelector("#st-rarpath").value = picked[0];
          const el = card.querySelector("#st-rar-status");
          el.textContent = "Save settings to apply, then this line shows the detected Rar.";
        }
      };
      card.querySelector("#st-check-now").onclick = async () => {
        const out = card.querySelector("#st-check-result");
        out.textContent = "Checking…";
        const upd = await checkForUpdate(true);
        out.textContent = upd?.available ? `v${upd.version} is available.` : upd?.newerWithoutAsset ? `v${upd.version} is out, but no installer for this PC yet.` : (upd ? "You're up to date." : "Could not check right now.");
      };
      fillAppVersion(card.querySelector("#st-version"));
      fillDownloadCount(card.querySelector("#st-downloads"));
      card.querySelector("#st-about-whatsnew").onclick = () => openWhatsNewDialog();
      card.querySelector("#st-about-report").onclick = () => openReportDialog();
    },
  });
}

/* ---------------- Report a problem ---------------- */
function openReportDialog() {
  const draft = (() => { try { return JSON.parse(localStorage.getItem("archiver_report_draft") || "{}"); } catch { return {}; } })();
  Dialog.open({
    title: "Report a problem", icon: "i-send", width: "wide",
    body: `
      <p>Describe what went wrong. Your report opens in your email app — nothing is sent until you press Send there.</p>
      <div class="field"><label class="f-label">Type</label>
        <select class="select-input" id="rp-type">
          <option ${draft.type === "Bug" ? "selected" : ""}>Bug</option>
          <option ${draft.type === "Crash" ? "selected" : ""}>Crash</option>
          <option ${draft.type === "Slow or stuck" ? "selected" : ""}>Slow or stuck</option>
          <option ${draft.type === "Feature idea" ? "selected" : ""}>Feature idea</option>
          <option ${draft.type === "Other" ? "selected" : ""}>Other</option>
        </select></div>
      <div class="field"><label class="f-label">What happened? *</label>
        <textarea class="textarea-input" id="rp-desc" placeholder="e.g. Extracting a 7z with a password froze at 40%">${esc(draft.description || "")}</textarea></div>
      <div class="field"><label class="f-label">Steps to make it happen again</label>
        <textarea class="textarea-input" id="rp-steps" placeholder="1. Open… 2. Click… 3. …">${esc(draft.steps || "")}</textarea></div>
      <div class="field"><label class="f-label">Your email (optional, for follow-up)</label>
        <input class="text-input" id="rp-email" type="email" value="${esc(draft.email || "")}" placeholder="you@example.com"></div>`,
    buttons: [
      { label: "Save draft", kind: "soft", action: (c, card) => { saveReportDraft(card); toast("Draft saved on this computer", "ok"); } },
      { label: "Copy report", kind: "soft", action: (c, card) => {
          if (!card.querySelector("#rp-desc").value.trim()) { toast("Describe the problem first", "error"); return; }
          navigator.clipboard?.writeText(reportText(card));
          toast("Report copied — paste it anywhere", "ok");
        } },
      { label: "Send via email", kind: "primary", action: async (c, card) => {
          const description = card.querySelector("#rp-desc").value.trim();
          if (!description) { toast("Describe the problem first", "error"); card.querySelector("#rp-desc").focus(); return; }
          saveReportDraft(card);
          try {
            const r = await call("report_problem_send", {
              type: card.querySelector("#rp-type").value, description,
              steps: card.querySelector("#rp-steps").value, email: card.querySelector("#rp-email").value,
            });
            if (r?.mailto) window.location.href = r.mailto;
            c(); toast("Your email app should open with the report ready", "ok");
          } catch (e) { errorDialog("Could not open email", String(e?.message || e)); }
        } },
    ],
    onOpen: () => { getAppVersion(); },
  });
}
function reportText(card) {
  return [
    "ZipRAR by CJVFX — problem report",
    "Type: " + card.querySelector("#rp-type").value,
    "",
    "What happened:",
    card.querySelector("#rp-desc").value,
    "",
    "Steps:",
    card.querySelector("#rp-steps").value || "(not provided)",
    "",
    "Contact: " + (card.querySelector("#rp-email").value || "(not provided)"),
    "App version: " + cachedAppVersion + " · " + "desktop",
  ].join("\n");
}
function saveReportDraft(card) {
  localStorage.setItem("archiver_report_draft", JSON.stringify({
    type: card.querySelector("#rp-type").value,
    description: card.querySelector("#rp-desc").value,
    steps: card.querySelector("#rp-steps").value,
    email: card.querySelector("#rp-email").value,
  }));
}

/* ---------------- Updates / What's new / About / Shortcuts ---------------- */
/* Family update standard: prompt with Update now / Later, What's
   New from the release notes, Later snoozes per version per day,
   manual Check for updates ignores the snooze, automatic checks
   fail silently, and the prompt waits while a job is running. */
const UPDATE_SNOOZE_KEY = "ziprar_update_snooze";
let updatePromptShown = false;
let pendingUpdatePrompt = false;
let updateInstallStarted = false;
let pendingUpdateInstall = null;
function todayKey() {
  const d = new Date();
  return d.getFullYear() + "-" + String(d.getMonth() + 1).padStart(2, "0") + "-" + String(d.getDate()).padStart(2, "0");
}
function updateSnoozed(version) {
  try {
    const s = JSON.parse(localStorage.getItem(UPDATE_SNOOZE_KEY) || "{}");
    return s.version === version && s.day === todayKey();
  } catch { return false; }
}
function snoozeUpdate(version) {
  try { localStorage.setItem(UPDATE_SNOOZE_KEY, JSON.stringify({ version, day: todayKey() })); } catch { /* storage unavailable: session latch still applies */ }
}
function jobsRunning() {
  return Array.from(state.jobs.values()).some((j) => j.state === "running" || j.state === "paused");
}
function cleanUpdateNotes(notes) {
  const items = [];
  let inWhatsNew = false;
  let sawHeading = false;
  for (const raw of String(notes || "").split("\n")) {
    const line = raw.trim();
    if (line.startsWith("#")) {
      sawHeading = true;
      if (/what'?s new/i.test(line)) { inWhatsNew = true; continue; }
      if (inWhatsNew) break;
      continue;
    }
    if (sawHeading && !inWhatsNew) continue;
    if (!line) continue;
    if (!/^[-*•]\s+/.test(line)) continue;
    const item = line.replace(/^[-*•]\s+/, "").replace(/\*\*/g, "").replace(/`/g, "").replace(/\[([^\]]+)\]\([^)]*\)/g, "$1").trim();
    if (item) items.push(item);
    if (items.length >= 8) break;
  }
  return items;
}

/* Update info/args casing: the backend serializes camelCase
   (downloadUrl) but older builds used snake_case (download_url),
   which left upd.downloadUrl undefined and made install_update
   fail with "missing required key downloadUrl". Normalize every
   check_update reply to camelCase, and send BOTH spellings to
   install_update (the backend accepts and merges either). */
function normalizeUpdateInfo(upd) {
  if (!upd || typeof upd !== "object") return upd;
  const pick = (camel, snake) => (upd[camel] !== undefined && upd[camel] !== null && upd[camel] !== "" ? upd[camel] : upd[snake]);
  return {
    ...upd,
    downloadUrl: pick("downloadUrl", "download_url") || "",
    assetName: pick("assetName", "asset_name") || "",
    assetSize: pick("assetSize", "asset_size") || 0,
    assetDigest: pick("assetDigest", "asset_digest") || "",
    newerWithoutAsset: !!(upd.newerWithoutAsset ?? upd.newer_without_asset),
  };
}
function updateInstallArgs(upd) {
  const u = normalizeUpdateInfo(upd) || {};
  return {
    args: {
      downloadUrl: u.downloadUrl,
      download_url: u.downloadUrl,
      assetName: u.assetName,
      asset_name: u.assetName,
      expectedSize: u.assetSize || null,
      expected_size: u.assetSize || null,
      expectedDigest: u.assetDigest || null,
      expected_digest: u.assetDigest || null,
    },
  };
}
async function checkForUpdate(manual) {
  try {
    const upd = normalizeUpdateInfo(await call("check_update", { beta: state.settings.betaChannel }));
    state.update = upd;
    renderTitlebar();
    if (upd?.available) {
      if (manual) showUpdateDialog(upd, true);
      else maybeAutoUpdatePrompt();
    } else if (manual && upd?.newerWithoutAsset) {
      toast(`ZipRAR v${upd.version} is out, but its release has no installer for this PC yet. Try again later.`, "info");
    } else if (manual) {
      toast("You're up to date", "ok");
    }
    return upd;
  } catch (e) {
    // Automatic checks fail silently; a manual check reports plainly.
    if (manual) toast("Could not check for updates. Check your connection and try again.", "error");
    return null;
  }
}
function maybeAutoUpdatePrompt() {
  const upd = state.update;
  if (!upd?.available || updatePromptShown) return;
  if (updateSnoozed(upd.version)) return;
  if (jobsRunning() || Dialog.stack.length > 0) { pendingUpdatePrompt = true; return; }
  showUpdateDialog(upd, false);
}
function showUpdateDialog(upd, force) {
  if (!upd?.available) return;
  if (updatePromptShown && !force) return;
  if (!force && (jobsRunning() || Dialog.stack.length > 0)) { pendingUpdatePrompt = true; return; }
  updatePromptShown = true;
  pendingUpdatePrompt = false;
  updateInstallStarted = false;
  const items = cleanUpdateNotes(upd.notes);
  const list = (items.length ? items : ["Bug fixes and improvements"]).map((n) => `<div class="d-list-item">${esc(n)}</div>`).join("");
  Dialog.open({
    title: `ZipRAR v${upd.version} is available`, icon: "i-spark", width: "wide", stacked: true,
    body: `<p><strong>What's New</strong></p>
      <div class="d-list">${list}</div>
      <p class="small muted">Update now downloads the update inside ZipRAR, checks it, and starts it — no browser needed. Your archives and settings stay as they are.</p>`,
    buttons: [
      { label: "Update now", kind: "primary", action: (c) => {
          updateInstallStarted = true;
          c();
          if (!upd.downloadUrl) {
            showUpdateError(upd, `The v${upd.version} release has no installer for this PC yet. Try again later.`);
            return;
          }
          if (jobsRunning()) {
            // The installer replaces files a running job may be
            // using: start the update as soon as the job ends.
            pendingUpdateInstall = upd;
            toast("Update will start when the current job finishes", "info");
            return;
          }
          startUpdateInstall(upd);
        } },
      { label: "Later", kind: "soft", action: (c) => { snoozeUpdate(upd.version); c(); } },
    ],
    onClose: () => { if (!updateInstallStarted) snoozeUpdate(upd.version); },
  });
}
async function startUpdateInstall(upd) {
  try {
    const jobId = await call("install_update", updateInstallArgs(upd));
    const job = trackJob(jobId, "update", "Downloading update v" + upd.version);
    job.updateInfo = upd;
    openProgressDialog(jobId);
  } catch (e) {
    const msg = String(e?.message || e);
    if (msg.startsWith("BUSY:") || jobsRunning()) {
      pendingUpdateInstall = upd;
      toast("Update will start when the current job finishes", "info");
      return;
    }
    showUpdateError(upd, msg);
  }
}
function tryStartPendingUpdateInstall() {
  if (!pendingUpdateInstall) return;
  if (jobsRunning() || Dialog.stack.length > 0) { setTimeout(tryStartPendingUpdateInstall, 800); return; }
  const upd = pendingUpdateInstall;
  pendingUpdateInstall = null;
  startUpdateInstall(upd);
}
function handleUpdateJobDone(job, p) {
  const upd = job.updateInfo || state.update;
  if (p.ok === false || p.error) {
    const msg = String(p.error || "The update failed.");
    if (/cancelled/i.test(msg)) {
      toast("Update download cancelled", "info");
      if (upd?.version) snoozeUpdate(upd.version);
      return;
    }
    showUpdateError(upd, msg);
    return;
  }
  const mode = p.report?.updateMode;
  const body = mode === "portable"
    ? "The update was downloaded and checked. ZipRAR will now close, apply the update, and reopen with the new version. A backup of the current version is kept in the update folder."
    : mode === "deb"
      ? "The update was downloaded and checked, and your software center was opened to install it. Finish the install there, then reopen ZipRAR."
      : mode === "appimage"
        ? "The update was downloaded and checked, and the new version has started. This window will close now."
        : "The update was downloaded and checked, and the installer has started. ZipRAR will close so setup can finish — follow the installer, then open ZipRAR again.";
  Dialog.open({
    title: `Update to v${upd?.version || ""} started`, icon: "i-spark", width: "wide", stacked: true,
    body: `<p>${esc(body)}</p>`,
    buttons: [{ label: "OK", kind: "primary" }],
  });
}
function showUpdateError(upd, message) {
  Dialog.open({
    title: "Update failed", icon: "i-warn", iconKind: "danger", width: "wide", stacked: true,
    body: `<p>${esc(message)}</p>
      <p class="small muted">Nothing was installed. Your current version of ZipRAR still works as before.</p>`,
    buttons: [
      { label: "Retry", kind: "primary", action: (c) => {
          c();
          if (!upd) return;
          if (jobsRunning()) {
            pendingUpdateInstall = upd;
            toast("Update will start when the current job finishes", "info");
            return;
          }
          startUpdateInstall(upd);
        } },
      { label: "Later", kind: "soft", action: (c) => { if (upd?.version) snoozeUpdate(upd.version); c(); } },
    ],
  });
}
function openWhatsNewDialog() {
  const upd = state.update;
  if (upd?.available) { showUpdateDialog(upd, true); return; }
  const version = upd?.version || cachedAppVersion;
  const notes = cleanUpdateNotes(upd?.notes);
  const items = notes.length ? notes : [
    "New CJVFX board design: AMOLED Purple Dark theme, sidebar navigation (Home, Create Archive, Extract Archive, Game Pack, Dupe Scan, Send-to-Phone, Settings, About) and the stacked-archive home screen.",
    "Archive View toolbar is now Open, Extract, Add, Test, Delete and More — every previous command is still there under More.",
    "Background progress now shows a big percentage, estimated time and current file, with Pause, Cancel and Run in background.",
    "Light theme stays readable and switching themes keeps you on the same screen. Your saved theme choice is kept.",
    "All archive functions are unchanged: ZIP/RAR/7z/TAR create and extract, low-space mode, Game Pack, Dupe Scan, Send-to-Phone and verified in-app updates.",
  ];
  Dialog.open({
    title: `What's new in v${version}`, icon: "i-spark", width: "wide",
    body: `<p>Highlights of this version of ZipRAR:</p>
      <div class="d-list">${items.map((n) => `<div class="d-list-item">${esc(n)}</div>`).join("")}</div>`,
    buttons: [{ label: "Nice", kind: "primary" }],
  });
}
function openAboutDialog() {
  Dialog.open({
    title: "About ZipRAR", icon: "i-archive",
    body: `<div style="text-align:center;padding:6px 0 2px">
        <span class="welcome-icon"><img src="ziprar-icon.png" alt="ZipRAR logo" style="width:52px;height:52px;border-radius:12px"></span>
        <h3 style="font-size:18px;margin:8px 0 2px">ZipRAR by CJVFX</h3>
        <p class="muted">A powerful ZIP and RAR manager for Windows and Linux.<br>Create. Extract. Manage. Made by Carl Justine Dagohoy.</p></div>
      <ul class="feature-checks">
        <li>${iconSvg("i-check")} Create &amp; extract archives (ZIP, RAR, 7z, TAR and more)</li>
        <li>${iconSvg("i-check")} Game Pack, Dupe Scan and Send-to-Phone</li>
        <li>${iconSvg("i-check")} Low-space extraction for nearly full drives</li>
        <li>${iconSvg("i-check")} In-app updates with SHA-256 verification</li>
      </ul>
      <table class="kv">
        <tr><td>Version</td><td id="about-version">—</td></tr>
        <tr><td>Platform</td><td>Windows 7/8/10/11 + Linux (Tauri)</td></tr>
        <tr><td>Formats</td><td>ZIP, 7z, RAR, TAR, GZ, XZ, ZST…</td></tr>
        <tr><td>Downloads</td><td id="about-downloads">—</td></tr>
      </table>`,
    buttons: [
      { label: "Website", kind: "soft", action: () => openExternal("https://ceejvfx.github.io/ziprar/") },
      { label: "License", kind: "soft", action: () => openExternal("https://github.com/ceejvfx/ziprar/blob/main/LICENSE") },
      { label: "Changelog", kind: "soft", action: () => openExternal("https://github.com/ceejvfx/ziprar/releases") },
      { label: "Close", kind: "primary" },
    ],
    onOpen: (card) => { fillAppVersion(card.querySelector("#about-version")); fillDownloadCount(card.querySelector("#about-downloads")); },
  });
}
async function fillDownloadCount(el) {
  if (!el) return;
  try {
    const d = await call("download_count", {});
    if (d && typeof d.total === "number") {
      el.textContent = d.total.toLocaleString("en-US") + " (Windows " + d.windows.toLocaleString("en-US") + " · Linux " + d.linux.toLocaleString("en-US") + ")";
    }
  } catch (e) { /* offline: keep the dash */ }
}
function openShortcutsDialog() {
  const rows = [
    ["Ctrl+O", "Open archive"], ["Ctrl+N", "Create archive"], ["Alt+A", "Add files"],
    ["Alt+E", "Extract"], ["Enter", "Open folder / preview file"], ["Backspace", "Up one folder"],
    ["Ctrl+F", "Search in archives"], ["Ctrl+A", "Select all"], ["Delete", "Delete selected entries"],
    ["F5", "Refresh"], ["Esc", "Close dialog"],
  ];
  infoDialog("Keyboard shortcuts", `<table class="sc-table">${rows.map(([k, v]) => `<tr><td><kbd>${esc(k)}</kbd></td><td>${esc(v)}</td></tr>`).join("")}</table>`, "i-info");
}

/* ---------------- First-run welcome + resume prompt ---------------- */
function maybeShowWelcome() {
  if (localStorage.getItem("archiver_welcomed")) return;
  // Launched from Explorer (right-click verb or double-click):
  // the requested action is already running; don't stack the
  // welcome dialog on top of it.
  if (state.launchedWithAction || state.archive || explorerExtractQueue.length || explorerExtractBusy) return;
  Dialog.open({
    title: "Start here", icon: "i-spark", width: "wide",
    body: `<p>Welcome to <strong>ZipRAR by CJVFX</strong> — a modern archiver with a layout WinRAR users already know. Pick a starting point:</p>
      <div class="d-list">
        <div class="d-list-item"><div class="li-title">${iconSvg("i-open", "sm")} Open an archive</div><div class="li-sub">Browse, extract, test, or repair ZIP, 7z, RAR and more.</div></div>
        <div class="d-list-item"><div class="li-title">${iconSvg("i-add", "sm")} Create an archive</div><div class="li-sub">Pack files with a password, split parts, or a Game Backup preset.</div></div>
        <div class="d-list-item"><div class="li-title">${iconSvg("i-settings", "sm")} Make it yours</div><div class="li-sub">Theme, context menu, and low-space extraction live in Settings.</div></div>
      </div>
      <p class="small muted">Tip: you can drag files or archives anywhere onto this window.</p>`,
    buttons: [
      { label: "Settings", kind: "soft", action: (c) => { localStorage.setItem("archiver_welcomed", "1"); c(); openSettingsDialog(); } },
      { label: "Create archive", kind: "soft", action: (c) => { localStorage.setItem("archiver_welcomed", "1"); c(); openCreateDialog(); } },
      { label: "Open archive", kind: "primary", action: (c) => { localStorage.setItem("archiver_welcomed", "1"); c(); pickAndOpen(); } },
    ],
    onClose: () => localStorage.setItem("archiver_welcomed", "1"),
  });
}
function openResumePrompt() {
  Dialog.open({
    title: "Unfinished job found", icon: "i-refresh", iconKind: "warn",
    body: `<p>Archiver was closed while a job was running. You can pick up where it left off — finished files are kept.</p>`,
    buttons: [
      { label: "Discard it", kind: "soft" },
      { label: "Resume job", kind: "primary", action: async (c) => {
          c();
          try {
            const jobId = await call("resume_pending_job", {});
            if (jobId) { trackJob(jobId, "resumed", "Resumed job"); openProgressDialog(jobId); }
            else toast("Nothing left to resume", "info");
          } catch (e) { errorDialog("Resume failed", String(e?.message || e)); }
        } },
    ],
  });
}

/* ---------------- Action dispatcher ---------------- */
async function doAction(act) {
  closeMenus();
  switch (act) {
    case "home": state.screen = "home"; render(); return;
    case "extract-nav":
      if (state.archive) { state.screen = "archive"; render(); return openExtractDialog(); }
      await pickAndOpen();
      if (state.archive) return openExtractDialog();
      return;
    case "open": return pickAndOpen();
    case "create": return openCreateDialog();
    case "add": {
      const picked = await call("pick_files", { multiple: true, directory: false });
      if (picked?.length) openCreateDialog(picked);
      return;
    }
    case "extract": return openExtractDialog();
    case "extract-here": return openExtractDialog({ here: true });
    case "test": return testArchive();
    case "view": {
      const sel = Array.from(state.selection)[0];
      const entry = state.archive?.entries.find((e) => e.path === sel);
      if (entry && !entry.is_dir) openEntry(entry);
      else if (entry?.is_dir) navigateTo(entry.path, true);
      else toast("Select a file to view", "info");
      return;
    }
    case "delete": return deleteSelected();
    case "info": return openInfoDialog();
    case "convert": return openConvertDialog();
    case "repair": return openRepairDialog();
    case "comment": return openCommentDialog();
    case "search": return openSearchDialog();
    case "checksum": return openChecksumDialog();
    case "dupe": return startDupeScan();
    case "benchmark": return openBenchmarkDialog();
    case "gamepack": return openGamePackDialog();
    case "phone": return openPhoneDialog();
    case "scheduler": return openSchedulerDialog();
    case "mount": return mountAsFolder();
    case "defender": return defenderScan();
    case "settings": return openSettingsDialog();
    case "report": return openReportDialog();
    case "whatsnew": return openWhatsNewDialog();
    case "check-update": return checkForUpdate(true);
    case "shortcuts": return openShortcutsDialog();
    case "about": return openAboutDialog();
    case "export": return openExportDialog();
    case "close-archive": return closeArchive();
    case "exit":
      try { await invokeFn("plugin:window|close"); } catch { window.close(); }
      return;
  }
}

/* ---------------- Wiring: menus, toolbar, sidebar ---------------- */
function wireChrome() {
  $$(".menu-btn").forEach((btn) => {
    btn.addEventListener("click", (e) => {
      e.stopPropagation();
      const menu = btn.closest(".menu");
      const wasOpen = menu.classList.contains("open");
      closeMenus();
      if (!wasOpen) menu.classList.add("open");
    });
    btn.addEventListener("mouseenter", () => {
      if ($(".menu.open")) { closeMenus(); btn.closest(".menu").classList.add("open"); }
    });
  });
  document.addEventListener("mousedown", (e) => { if (!e.target.closest(".menu")) closeMenus(); });
  document.addEventListener("click", (e) => {
    const b = e.target.closest("[data-act]");
    if (b && !b.disabled) doAction(b.dataset.act);
  });
  $$(".nav-item[data-nav='home']").forEach((b) => b.onclick = () => doAction("home"));
  fillAppVersion($("#side-version"), "ZipRAR v");
  $("#nav-up").onclick = goUp;
  $("#nav-back").onclick = goBack;
  $("#nav-refresh").onclick = async () => {
    if (state.archive) { const { path } = state.archive; const pw = state.password; const cwd = state.cwd; await openArchive(path, pw); state.cwd = cwd; render(); }
    else { await refreshRecentsFavorites(); render(); }
  };
  $("#folder-empty-up").onclick = goUp;
  $("#fav-toggle").onclick = async () => {
    if (!state.archive) return;
    try {
      await call("toggle_favorite", { path: state.archive.path });
      await refreshRecentsFavorites();
      render();
    } catch (e) { toast("Favorite toggle failed", "error"); }
  };
  $("#sidebar-toggle").onclick = async () => { state.settings.sidebar = !state.settings.sidebar; await saveSettings(); renderSidebar(); };
  $("#view-table-btn").onclick = async () => { state.view = "table"; state.settings.view = "table"; await saveSettings(); renderContent(); };
  $("#view-grid-btn").onclick = async () => { state.view = "grid"; state.settings.view = "grid"; await saveSettings(); renderContent(); };
  $("#theme-toggle").onclick = async () => {
    state.settings.theme = effectiveTheme() === "dark" ? "light" : "dark";
    await saveSettings(); applyTheme();
    toast(state.settings.theme === "dark" ? "Dark theme on" : "Light theme on", "info");
  };
  $("#update-pill").onclick = openWhatsNewDialog;
  $("#job-panel-close").onclick = () => { $("#job-panel").hidden = true; };
  let filterTimer = null;
  $("#filter-input").addEventListener("input", (e) => {
    clearTimeout(filterTimer);
    filterTimer = setTimeout(() => { state.filter = e.target.value.trim(); state.selection.clear(); renderContent(); renderStatus(); }, 120);
  });
  $$("#file-table thead th.sortable").forEach((th) => th.onclick = () => {
    const key = th.dataset.sort;
    if (state.sort.key === key) state.sort.dir *= -1; else state.sort = { key, dir: 1 };
    renderContent();
  });
  // Click empty table area clears selection
  $("#table-wrap").addEventListener("mousedown", (e) => { if (e.target === e.currentTarget || e.target.tagName === "TABLE") { state.selection.clear(); updateSelectionClasses(); renderStatus(); updateToolbarState(); } });
}

/* ---------------- Keyboard shortcuts (WinRAR-familiar) ---------------- */
function wireKeyboard() {
  document.addEventListener("keydown", (e) => {
    const inField = /INPUT|TEXTAREA|SELECT/.test(document.activeElement?.tagName || "");
    const dialogOpen = Dialog.stack.length > 0;
    if (e.altKey && (e.key === "e" || e.key === "E")) { e.preventDefault(); if (!dialogOpen) openExtractDialog(); return; }
    if (e.altKey && (e.key === "a" || e.key === "A")) { e.preventDefault(); if (!dialogOpen) doAction("add"); return; }
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "o") { e.preventDefault(); if (!dialogOpen) pickAndOpen(); return; }
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "n") { e.preventDefault(); if (!dialogOpen) openCreateDialog(); return; }
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f") { e.preventDefault(); if (!dialogOpen) openSearchDialog(); return; }
    if (dialogOpen || inField) return;
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "a") {
      e.preventDefault();
      state.visibleRows.forEach((r) => state.selection.add(r.path));
      updateSelectionClasses(); renderStatus(); updateToolbarState();
      return;
    }
    if (e.key === "Enter") {
      const sel = Array.from(state.selection)[0];
      const entry = currentChildren().find((r) => r.path === sel);
      if (entry) { entry.is_dir ? navigateTo(entry.path, true) : openEntry(entry); }
      return;
    }
    if (e.key === "Backspace") { e.preventDefault(); goUp(); return; }
    if (e.key === "Delete") { deleteSelected(); return; }
    if (e.key === "F5") { e.preventDefault(); $("#nav-refresh").click(); return; }
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      const rows = state.visibleRows;
      if (!rows.length) return;
      e.preventDefault();
      const cur = rows.findIndex((r) => state.selection.has(r.path));
      const next = e.key === "ArrowDown" ? Math.min(rows.length - 1, cur + 1) : Math.max(0, cur - 1);
      state.selection.clear(); state.selection.add(rows[next].path); state.lastClicked = next;
      while (state.renderedCount <= next) appendNextChunk();
      updateSelectionClasses(); renderStatus(); updateToolbarState();
      $(`#file-tbody tr[data-index="${next}"], #file-grid .grid-tile[data-index="${next}"]`)?.scrollIntoView({ block: "nearest" });
    }
  });
}

/* ---------------- Drag & drop onto window ---------------- */
function wireDrop() {
  const overlay = $("#drop-overlay");
  let depth = 0;
  window.addEventListener("dragenter", (e) => { e.preventDefault(); depth++; overlay.hidden = false; });
  window.addEventListener("dragleave", () => { depth = Math.max(0, depth - 1); if (!depth) overlay.hidden = true; });
  window.addEventListener("dragover", (e) => e.preventDefault());
  window.addEventListener("drop", (e) => {
    e.preventDefault(); depth = 0; overlay.hidden = true;
    const files = Array.from(e.dataTransfer?.files || []);
    // Tauri: file.path is available on dropped files in the webview.
    const paths = files.map((f) => f.path || f.name);
    if (!paths.length) return;
    if (paths.length === 1 && isArchivePath(paths[0])) openArchive(paths[0]);
    else openCreateDialog(paths);
  });
}

/* ---------------- Init ---------------- */
let _inited = false;
async function init() {
  if (_inited) return;
  _inited = true;
  await loadSettings();
  getAppVersion();
  applyTheme();
  wireChrome();
  wireKeyboard();
  wireDrop();
  wireContentEvents();

  onEvent("job-progress", handleJobProgress);
  onEvent("job-done", handleJobDone);
  onEvent("job-conflict", handleJobConflict);
  onEvent("resume-available", () => openResumePrompt());
  onEvent("cli-open", (p) => {
    const paths = p?.paths || [];
    if (paths.length) state.launchedWithAction = true;
    if (paths.length === 1 && isArchivePath(paths[0])) openArchive(paths[0]);
    else if (paths.length) openCreateDialog(paths);
  });
  const seenCliActions = new Set();
  const cliOnce = (key) => { if (seenCliActions.has(key)) return false; seenCliActions.add(key); return true; };
  onEvent("cli-extract", (p) => {
    const paths = p?.paths || [];
    if (!cliOnce("extract|" + (p?.mode || "here") + "|" + paths.join("|"))) return;
    queueExplorerExtract(paths, p?.mode || "here");
  });
  onEvent("cli-test", async (p) => {
    if (!p?.path || !cliOnce("test|" + p.path)) return;
    await openArchive(p.path);
    if (state.archive) testArchive();
  });
  // Pull the launch verb directly too: a slow webview load can
  // miss the event emits, and dedupe above prevents double runs.
  try {
    const pending = await call("take_pending_cli", {});
    if (pending) state.launchedWithAction = true;
    if (pending?.kind === "extract" && cliOnce("extract|" + (pending.mode || "here") + "|" + (pending.paths || []).join("|"))) {
      queueExplorerExtract(pending.paths || [], pending.mode || "here");
    } else if (pending?.kind === "test" && pending.path && cliOnce("test|" + pending.path)) {
      await openArchive(pending.path);
      if (state.archive) testArchive();
    } else if (pending?.kind === "open" && cliOnce("open|" + (pending.paths || []).join("|"))) {
      const paths = pending.paths || [];
      if (paths.length === 1 && isArchivePath(paths[0])) openArchive(paths[0]);
      else if (paths.length) openCreateDialog(paths);
    }
  } catch { /* older backend: events only */ }

  await refreshRecentsFavorites();
  await refreshStats();
  render();

  maybeShowWelcome();
  if (state.settings.autoCheckUpdates) setTimeout(() => checkForUpdate(false), 1200);
}
document.addEventListener("DOMContentLoaded", init);
