//! Built-in pages (new tab, history, bookmarks, settings) served through the
//! custom `rushrome://` protocol.

use crate::store::{Store, ENGINES};
use serde_json::{json, Value};
use std::{
    borrow::Cow,
    sync::{Arc, Mutex},
};
use wry::http::{Request, Response};

pub const SCHEME: &str = "rushrome";

/// URL that loads a built-in page in a webview.
/// On Windows/Android, wry exposes custom protocols as `http://<scheme>.<host>/`.
pub fn internal_url(page: &str) -> String {
    if cfg!(any(target_os = "windows", target_os = "android")) {
        format!("http://{SCHEME}.{page}/")
    } else {
        format!("{SCHEME}://{page}")
    }
}

/// If `url` is a built-in page, returns its name ("history", "newtab", ...).
pub fn page_of(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix(&format!("{SCHEME}://"))
        .or_else(|| url.strip_prefix(&format!("http://{SCHEME}.")))
        .or_else(|| url.strip_prefix(&format!("https://{SCHEME}.")))?;
    let name: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    (!name.is_empty()).then_some(name)
}

/// Address-bar text for a URL: built-in pages show as `rushrome://name`,
/// and the new tab page shows an empty bar.
#[cfg(not(target_os = "android"))]
pub fn display_url(url: &str) -> String {
    match page_of(url) {
        Some(p) if p == "newtab" => String::new(),
        Some(p) => format!("{SCHEME}://{p}"),
        None => url.to_string(),
    }
}

pub fn serve(store: &Arc<Mutex<Store>>, req: Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let page = page_of(&req.uri().to_string()).unwrap_or_default();
    let store = store.lock().unwrap();
    let dark = match store.settings.theme.as_str() {
        "dark" => "dark",
        "light" => "light",
        _ => "system",
    };
    let (title, data, body) = match page.as_str() {
        "newtab" => (
            "New Tab",
            json!({
                "engine": store.engine().name,
                "bookmarks": store.bookmarks.iter().rev().take(12).collect::<Vec<_>>(),
                "logo": LOGO,
            }),
            NEWTAB,
        ),
        "downloads" => (
            "Downloads",
            json!({
                "downloads": store.downloads.iter().rev().map(|d| json!({
                    "id": d.id, "url": d.url, "name": d.file_name(), "path": d.path,
                    "state": d.state, "started_at": d.started_at,
                })).collect::<Vec<_>>(),
                "android": cfg!(target_os = "android"),
            }),
            DOWNLOADS,
        ),
        // Desktop: memory of the browser and each tab, filled in live.
        "tasks" => ("Task Manager", json!({}), TASKS),
        // Android only: tab switcher and full-screen address bar.
        "tabs" => (
            "Tabs",
            json!({ "tabs": store.session_tabs, "active": store.session_active }),
            TABS,
        ),
        "omnibox" => (
            "Search or type URL",
            json!({
                "engine": store.engine().name,
                "current": store.session_tabs.get(store.session_active).map(|t| t.1.clone()).unwrap_or_default(),
            }),
            OMNIBOX,
        ),
        "history" => (
            "History",
            json!({ "history": store.history.iter().rev().collect::<Vec<_>>() }),
            HISTORY,
        ),
        "bookmarks" => (
            "Bookmarks",
            json!({ "bookmarks": store.bookmarks.iter().rev().collect::<Vec<_>>() }),
            BOOKMARKS,
        ),
        "settings" => (
            "Settings",
            json!({
                "engine": store.settings.search_engine,
                "theme": store.settings.theme,
                "engines": ENGINES.iter().map(|e| json!({"key": e.key, "name": e.name})).collect::<Vec<_>>(),
                "startup": store.settings.startup,
                "homepage": store.settings.homepage,
                "downloadDir": store.settings.download_dir,
                "defaultDownloadDir": dirs::download_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default(),
                "askDownload": store.settings.ask_download,
                "adblock": store.settings.adblock,
                "allow": store.settings.adblock_allow,
                "blockDomains": crate::adblock::domains().count(),
                "sleepTabs": store.settings.sleep_tabs,
                "importFrom": import_sources(),
                "android": cfg!(target_os = "android"),
            }),
            SETTINGS,
        ),
        _ => ("Not found", json!({}), NOT_FOUND),
    };
    drop(store);

    // `</` must not appear raw inside the inline <script>.
    let data = data.to_string().replace("</", "<\\/");
    let html = format!(
        r#"<!DOCTYPE html><html class="theme-{dark}"><head><meta charset="utf-8"><title>{title}</title>
<meta name="viewport" content="width=device-width,initial-scale=1,viewport-fit=cover"><style>{CSS}</style></head>
<body><script>const DATA = {data};
const post = (type, d = {{}}) => window.ipc.postMessage(JSON.stringify({{type, ...d}}));
const esc = s => String(s ?? '').replace(/[&<>"']/g, c => ({{'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}}[c]));
const host = u => {{ try {{ return new URL(u).host }} catch {{ return u }} }};
const icon = u => {{ try {{ return new URL(u).origin + '/favicon.ico' }} catch {{ return '' }} }};
</script>{body}</body></html>"#
    );
    Response::builder()
        .header("Content-Type", "text/html; charset=utf-8")
        .body(Cow::Owned(html.into_bytes()))
        .unwrap()
}

const CSS: &str = r#"
:root { --bg:#ffffff; --fg:#1f1f1f; --muted:#5f6368; --card:#f1f3f4; --line:#e3e3e3; --accent:#1a73e8; --hover:#e8eaed; }
@media (prefers-color-scheme: dark) { html.theme-system { --bg:#202124; --fg:#e8eaed; --muted:#9aa0a6; --card:#2d2e31; --line:#3c4043; --accent:#8ab4f8; --hover:#35363a; } }
html.theme-dark { --bg:#202124; --fg:#e8eaed; --muted:#9aa0a6; --card:#2d2e31; --line:#3c4043; --accent:#8ab4f8; --hover:#35363a; }
* { box-sizing:border-box; }
body { margin:0; font:14px/1.45 -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif; background:var(--bg); color:var(--fg); }
main { max-width:860px; margin:0 auto; padding:40px 24px; }
h1 { font-size:24px; font-weight:500; margin:0 0 20px; display:flex; align-items:center; justify-content:space-between; gap:12px; }
h1 button { font-size:13px; }
h2 { font-size:13px; font-weight:600; color:var(--muted); margin:28px 0 8px; text-transform:uppercase; letter-spacing:.04em; }
a { color:inherit; text-decoration:none; }
button { font:inherit; color:var(--accent); background:transparent; border:1px solid var(--line); border-radius:18px; padding:6px 14px; cursor:pointer; }
button:hover { background:var(--hover); }
input[type=search], input[type=text] { font:inherit; color:var(--fg); background:var(--card); border:1px solid transparent; border-radius:24px; padding:10px 18px; outline:none; width:100%; }
input:focus { border-color:var(--accent); background:var(--bg); }
.list { border:1px solid var(--line); border-radius:12px; overflow:hidden; }
.row { display:flex; align-items:center; gap:12px; padding:8px 14px; border-top:1px solid var(--line); }
.row:first-child { border-top:0; }
.row:hover { background:var(--hover); }
.row .time { color:var(--muted); font-size:12px; width:64px; flex:none; }
.row img, .fav { width:16px; height:16px; flex:none; border-radius:3px; }
.row .main { flex:1; min-width:0; display:flex; gap:10px; align-items:baseline; }
.row .t { white-space:nowrap; overflow:hidden; text-overflow:ellipsis; }
.row .h { color:var(--muted); font-size:12px; white-space:nowrap; overflow:hidden; text-overflow:ellipsis; }
.x { border:0; border-radius:50%; width:28px; height:28px; padding:0; color:var(--muted); visibility:hidden; }
.row:hover .x { visibility:visible; }
.empty { color:var(--muted); padding:40px 0; text-align:center; }
.opt { display:flex; align-items:center; gap:10px; padding:10px 14px; border-top:1px solid var(--line); cursor:pointer; }
.opt:first-child { border-top:0; }
.opt:hover { background:var(--hover); }
.opt .grow { flex:1; min-width:0; }
.opt .sub { color:var(--muted); font-size:12px; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
.opt input[type=text] { padding:7px 14px; }
select { font:inherit; color:var(--fg); background:var(--card); border:1px solid var(--line); border-radius:8px; padding:6px 10px; }
input[type=radio], input[type=checkbox] { accent-color:var(--accent); width:16px; height:16px; margin:0; flex:none; }
.bar { height:4px; border-radius:2px; background:var(--line); overflow:hidden; width:100%; margin-top:4px; }
.bar i { display:block; height:100%; width:0; background:var(--accent); transition:width .4s; }
.bar.indet i { width:30%; animation:indet 1.2s ease-in-out infinite; }
@keyframes indet { from { margin-left:-30%; } to { margin-left:100%; } }
"#;

const NEWTAB: &str = r#"
<style>
 main { padding-top:16vh; text-align:center; }
 .logo { display:flex; align-items:center; justify-content:center; gap:14px; font-size:44px; font-weight:650; letter-spacing:-1.5px; margin-bottom:30px; }
 .logo svg { width:72px; height:72px; }
 .logo b { font-weight:650; background:linear-gradient(90deg,#ff7a3d,#e4257d 60%,#6b3bea); -webkit-background-clip:text; background-clip:text; color:transparent; }
 @media (max-width:600px) { main { padding-top:10vh; } .logo { font-size:34px; } .logo svg { width:56px; height:56px; } }
 form { max-width:580px; margin:0 auto; }
 form input { padding:14px 22px; font-size:16px; box-shadow:0 1px 6px rgba(0,0,0,.08); }
 .tiles { display:flex; flex-wrap:wrap; justify-content:center; gap:8px; max-width:640px; margin:40px auto 0; }
 .tile { width:104px; padding:14px 6px 10px; border-radius:12px; display:flex; flex-direction:column; align-items:center; gap:8px; }
 .tile:hover { background:var(--hover); }
 .tile .ic { width:48px; height:48px; border-radius:50%; background:var(--card); display:grid; place-items:center; }
 .tile .ic img { width:24px; height:24px; }
 .tile .n { font-size:12px; width:100%; white-space:nowrap; overflow:hidden; text-overflow:ellipsis; }
</style>
<main>
 <div class="logo" id="logo"></div>
 <form id="f"><input id="q" type="search" autocomplete="off"></form>
 <div class="tiles" id="tiles"></div>
</main>
<script>
 logo.innerHTML = DATA.logo + '<span><b>Rush</b>rome</span>';
 q.placeholder = 'Search ' + DATA.engine + ' or type a URL';
 f.onsubmit = e => { e.preventDefault(); if (q.value.trim()) post('search', {q: q.value}); };
 tiles.innerHTML = DATA.bookmarks.map(b => `<a class="tile" href="${esc(b.url)}" title="${esc(b.title)}">
   <div class="ic"><img src="${esc(icon(b.url))}" onerror="this.replaceWith(document.createTextNode('${esc(host(b.url)[0]||'?').toUpperCase()}'))"></div>
   <div class="n">${esc(b.title || host(b.url))}</div></a>`).join('');
</script>
"#;

const HISTORY: &str = r#"
<main>
 <h1>History <button id="clear">Clear browsing data</button></h1>
 <input id="filter" type="search" placeholder="Search history" autocomplete="off">
 <div id="out"></div>
</main>
<script>
 const fmtDay = d => {
   const today = new Date(); today.setHours(0,0,0,0);
   const diff = Math.round((today - new Date(d).setHours(0,0,0,0)) / 864e5);
   const s = d.toLocaleDateString(undefined, {weekday:'long', month:'long', day:'numeric', year:'numeric'});
   return diff === 0 ? 'Today - ' + s : diff === 1 ? 'Yesterday - ' + s : s;
 };
 function draw() {
   const f = filter.value.toLowerCase();
   const items = DATA.history.filter(h => !f || h.url.toLowerCase().includes(f) || (h.title||'').toLowerCase().includes(f));
   if (!items.length) { out.innerHTML = '<div class="empty">' + (f ? 'No results' : 'Your browsing history will appear here') + '</div>'; return; }
   let html = '', day = null;
   for (const h of items) {
     const d = new Date(h.visited_at * 1000), k = d.toDateString();
     if (k !== day) { if (day) html += '</div>'; day = k; html += `<h2>${esc(fmtDay(d))}</h2><div class="list">`; }
     html += `<div class="row"><span class="time">${d.toLocaleTimeString(undefined,{hour:'numeric',minute:'2-digit'})}</span>
       <img src="${esc(icon(h.url))}" onerror="this.style.visibility='hidden'">
       <a class="main" href="${esc(h.url)}"><span class="t">${esc(h.title || h.url)}</span><span class="h">${esc(host(h.url))}</span></a>
       <button class="x" title="Remove" data-u="${esc(h.url)}" data-t="${h.visited_at}">✕</button></div>`;
   }
   out.innerHTML = html + '</div>';
 }
 out.onclick = e => { const b = e.target.closest('.x'); if (b) post('deleteHistory', {url: b.dataset.u, visited_at: +b.dataset.t}); };
 clear.onclick = () => { if (confirm('Clear all browsing history?')) post('clearHistory'); };
 filter.oninput = draw; draw();
</script>
"#;

const BOOKMARKS: &str = r#"
<main>
 <h1>Bookmarks</h1>
 <input id="filter" type="search" placeholder="Search bookmarks" autocomplete="off">
 <h2>All bookmarks</h2>
 <div id="out"></div>
</main>
<script>
 function draw() {
   const f = filter.value.toLowerCase();
   const items = DATA.bookmarks.filter(b => !f || b.url.toLowerCase().includes(f) || b.title.toLowerCase().includes(f));
   out.innerHTML = !items.length ? '<div class="empty">' + (f ? 'No results' : 'Click the ☆ in the address bar to bookmark a page') + '</div>'
     : '<div class="list">' + items.map(b => `<div class="row">
       <img src="${esc(icon(b.url))}" onerror="this.style.visibility='hidden'">
       <a class="main" href="${esc(b.url)}"><span class="t">${esc(b.title)}</span><span class="h">${esc(b.url)}</span></a>
       <button class="x" title="Delete" data-u="${esc(b.url)}">✕</button></div>`).join('') + '</div>';
 }
 out.onclick = e => { const b = e.target.closest('.x'); if (b) post('removeBookmark', {url: b.dataset.u}); };
 filter.oninput = draw; draw();
</script>
"#;

const SETTINGS: &str = r#"
<main>
 <h1>Settings</h1>
 <h2>On start-up</h2>
 <div class="list" id="startup"></div>
 <h2>Home page</h2>
 <div class="list"><div class="opt"><input type="text" id="home" placeholder="New Tab page" autocomplete="off" spellcheck="false"></div></div>
 <h2>Search engine</h2>
 <div class="list" id="engines"></div>
 <h2>Appearance</h2>
 <div class="list" id="themes"></div>
 <div id="dlbox">
  <h2>Downloads</h2>
  <div class="list">
   <div class="opt"><div class="grow"><div>Location</div><div class="sub" id="dldir"></div></div>
     <button id="dlreset" hidden>Reset</button><button id="dlchange">Change</button></div>
   <label class="opt"><input type="checkbox" id="ask"> Ask where to save each file before downloading</label>
  </div>
 </div>
 <div id="memsec">
  <h2>Memory saver</h2>
  <div class="list">
   <div class="opt"><div class="grow"><div>Put inactive tabs to sleep</div>
     <div class="sub">A sleeping tab uses no memory and reloads when you open it. Tabs playing sound or video stay awake. <a href="rushrome://tasks" style="color:var(--accent)">See memory use</a></div></div>
    <select id="sleep"><option value="5">After 5 minutes</option><option value="15">After 15 minutes</option>
     <option value="30">After 30 minutes</option><option value="60">After 1 hour</option>
     <option value="120">After 2 hours</option><option value="0">Never</option></select></div>
  </div>
 </div>
 <div id="impsec">
  <h2>Import bookmarks</h2>
  <div class="list" id="imp"></div>
 </div>
 <h2>Ad &amp; tracker blocking</h2>
 <div class="list">
  <label class="opt"><input type="checkbox" id="adblock"><div class="grow"><div>Block ads and trackers</div>
    <div class="sub" id="adsub"></div></div></label>
  <div id="allow"></div>
 </div>
 <h2>Clear browsing data</h2>
 <div class="list">
  <div class="opt">Time range <select id="range">
    <option value="3600">Last hour</option><option value="86400">Last 24 hours</option>
    <option value="604800">Last 7 days</option><option value="2419200">Last 4 weeks</option>
    <option value="0" selected>All time</option></select></div>
  <label class="opt"><input type="checkbox" id="cHistory" checked> Browsing history</label>
  <label class="opt" id="cDlRow"><input type="checkbox" id="cDownloads" checked> Download list <span class="sub">(files stay on disk)</span></label>
  <label class="opt"><input type="checkbox" id="cCookies"><div class="grow"><div>Cookies, site data and cached files</div>
    <div class="sub">Signs you out of most sites. Always clears everything, whatever the time range.</div></div></label>
  <div class="opt" style="justify-content:flex-end"><button id="clear">Clear data</button></div>
 </div>
</main>
<script>
 const radios = (el, name, items, cur) => el.innerHTML = items.map(([k, n]) =>
   `<label class="opt"><input type="radio" name="${name}" value="${esc(k)}" ${k===cur?'checked':''}> ${esc(n)}</label>`).join('');
 radios(startup, 's', [['newtab','Open the New Tab page'],['continue','Continue where you left off'],['home','Open the home page']], DATA.startup);
 radios(engines, 'e', DATA.engines.map(e => [e.key, e.name]), DATA.engine);
 radios(themes, 't', [['system','Use system setting'],['light','Light'],['dark','Dark']], DATA.theme);
 startup.onchange = e => post('setStartup', {value: e.target.value});
 engines.onchange = e => post('setEngine', {key: e.target.value});
 themes.onchange = e => post('setTheme', {value: e.target.value});
 home.value = DATA.homepage;
 home.onchange = () => post('setHomepage', {value: home.value});
 home.onkeydown = e => { if (e.key === 'Enter') home.blur(); };

 if (DATA.android) { dlbox.remove(); cDlRow.remove(); }
 else {
   dldir.textContent = DATA.downloadDir || DATA.defaultDownloadDir;
   dlreset.hidden = !DATA.downloadDir;
   dlchange.onclick = () => post('chooseDownloadDir');
   dlreset.onclick = () => post('resetDownloadDir');
   ask.checked = DATA.askDownload;
   ask.onchange = () => post('setAskDownload', {value: ask.checked});
 }

 if (DATA.android) memsec.remove();
 else { sleep.value = String(DATA.sleepTabs); sleep.onchange = () => post('setSleepTabs', {value: +sleep.value}); }

 if (DATA.android) impsec.remove();
 else {
   imp.innerHTML = DATA.importFrom.length
     ? DATA.importFrom.map(b => `<div class="opt"><span class="grow">${esc(b.name)}</span>
         <button data-imp="${esc(b.key)}">Import bookmarks</button></div>`).join('')
     : '<div class="opt"><span class="grow sub">No other browsers found. Rushrome can import from Chrome, Brave, Edge, Arc, Vivaldi and Chromium.</span></div>';
   imp.onclick = e => { const b = e.target.closest('[data-imp]'); if (b) post('importBookmarks', {from: b.dataset.imp}); };
 }

 adblock.checked = DATA.adblock;
 adsub.textContent = `Blocks ${DATA.blockDomains} known ad and tracking networks when other sites load them.`;
 adblock.onchange = () => post('setAdblock', {value: adblock.checked});
 allow.innerHTML = DATA.allow.map(h => `<div class="opt"><span class="grow">Allowed on <b>${esc(h)}</b></span>
   <button class="x" style="visibility:visible" title="Block ads on this site again" data-h="${esc(h)}">✕</button></div>`).join('');
 allow.onclick = e => { const b = e.target.closest('[data-h]'); if (b) post('removeAllow', {host: b.dataset.h}); };

 clear.onclick = () => {
   const d = { range: +range.value, history: cHistory.checked, downloads: !!(window.cDownloads && cDownloads.checked), cookies: cCookies.checked };
   if (!d.history && !d.downloads && !d.cookies) return;
   if (confirm('Clear the selected browsing data? This cannot be undone.')) post('clearData', d);
 };
</script>
"#;

/// Browsers whose bookmarks can be imported, for the settings page.
fn import_sources() -> Value {
    #[cfg(not(target_os = "android"))]
    return crate::import::sources().iter().map(|s| json!({ "key": s.key, "name": s.name })).collect();
    #[cfg(target_os = "android")]
    return json!([]);
}

pub const LOGO: &str = include_str!("../assets/logo.svg");

const DOWNLOADS: &str = r#"
<main>
 <h1>Downloads <button id="clear">Clear all</button></h1>
 <div id="out"></div>
</main>
<script>
 if (DATA.android) {
   clear.remove();
   out.innerHTML = '<div class="empty">Files you download are saved to your Downloads folder.<br>Open the <b>Files</b> or <b>Downloads</b> app to see them.</div>';
 } else {
   const st = d => d.state === 'active' ? 'Downloading…' : d.state === 'failed' ? 'Failed' : '';
   const size = n => n < 1e3 ? n + ' B' : n < 1e6 ? (n/1e3).toFixed(0) + ' KB' : n < 1e9 ? (n/1e6).toFixed(1) + ' MB' : (n/1e9).toFixed(2) + ' GB';
   out.innerHTML = !DATA.downloads.length ? '<div class="empty">Files you download appear here</div>'
     : '<div class="list">' + DATA.downloads.map(d => `<div class="row">
       <span class="time">${new Date(d.started_at*1000).toLocaleDateString(undefined,{month:'short',day:'numeric'})}</span>
       <div class="main" style="flex-direction:column;gap:2px;align-items:flex-start">
         <span class="t" style="${d.state==='failed'?'text-decoration:line-through;opacity:.6':''}">${esc(d.name)}</span>
         <span class="h" id="h${d.id}">${esc(st(d) || host(d.url))}</span>
         ${d.state==='active' ? `<div class="bar indet" id="b${d.id}"><i></i></div>` : ''}</div>
       ${d.state==='done' ? `<button data-a="openDownload" data-id="${d.id}">Open</button>
         <button data-a="showDownload" data-id="${d.id}">Show in folder</button>` : ''}</div>`).join('') + '</div>';
   out.onclick = e => { const b = e.target.closest('[data-a]'); if (b) post(b.dataset.a, {id: +b.dataset.id}); };
   clear.onclick = () => post('clearDownloads');
   // Live progress pushed by the browser: {id: {got, total}}.
   window.setProgress = p => {
     for (const [id, {got, total}] of Object.entries(p)) {
       const h = document.getElementById('h' + id), b = document.getElementById('b' + id);
       if (!h || !b) continue;
       if (total) {
         const pct = Math.min(100, Math.floor(got / total * 100));
         h.textContent = `${pct}% · ${size(got)} of ${size(total)}`;
         b.classList.remove('indet'); b.firstChild.style.width = pct + '%';
       } else {
         h.textContent = `${size(got)} downloaded`;
       }
     }
   };
 }
</script>
"#;

const TASKS: &str = r#"
<style>
 .sum { display:flex; gap:28px; margin:-4px 0 18px; color:var(--muted); }
 .sum b { display:block; font-size:22px; color:var(--fg); font-weight:600; }
 .mem { width:84px; text-align:right; font-variant-numeric:tabular-nums; flex:none; }
 .state { width:170px; color:var(--muted); font-size:12px; flex:none; }
 .acts { width:200px; display:flex; gap:6px; justify-content:flex-end; flex:none; }
 .acts button { padding:3px 10px; font-size:12px; }
 .row.asleep .t { opacity:.6; }
 .row .main > span { max-width:100%; }
 .note { color:var(--muted); font-size:12px; margin-top:12px; }
</style>
<main>
 <h1>Task Manager</h1>
 <div class="sum"><div>Total<b id="total">…</b></div><div>Browser<b id="browser">…</b></div><div>Tabs awake<b id="awake">…</b></div></div>
 <div class="list" id="out"><div class="empty">Measuring…</div></div>
 <p class="note" id="note">Updates every two seconds. Tabs of the same site can share one process, so they show the same number; the total counts it once.
 Shared graphics and network processes aren't included. A sleeping tab uses no memory and reloads when you open it.</p>
</main>
<script>
 const fmt = b => b == null ? '–' : b >= 1073741824 ? (b / 1073741824).toFixed(1) + ' GB' : Math.round(b / 1048576) + ' MB';
 window.setTasks = r => {
   if (!r.measured) {
     out.innerHTML = '<div class="empty">Memory use isn’t shown on this system.</div>';
     total.textContent = browser.textContent = awake.textContent = '–';
     return;
   }
   total.textContent = fmt(r.total);
   browser.textContent = fmt(r.browser);
   awake.textContent = `${r.tabs.filter(t => !t.asleep).length} of ${r.tabs.length}`;
   const tabs = [...r.tabs].sort((a, b) => (b.mem || 0) - (a.mem || 0));
   out.innerHTML = tabs.map(t => {
     const state = t.asleep ? 'Asleep' : [t.active ? 'In front' : 'Background', t.private ? 'private' : '',
       t.shared ? `shares a process with ${t.shared} other tab${t.shared > 1 ? 's' : ''}` : ''].filter(Boolean).join(' · ');
     return `<div class="row ${t.asleep ? 'asleep' : ''}">
       <div class="main" style="flex-direction:column;gap:2px;align-items:flex-start">
         <span class="t">${esc(t.title)}</span><span class="h">${esc(t.url || 'New Tab')}</span></div>
       <span class="state">${state}</span>
       <span class="mem">${t.asleep ? '0 MB' : fmt(t.mem)}</span>
       <span class="acts"><button data-a="showTab" data-id="${t.id}">Show</button>
         ${t.asleep || t.active || t.private ? '' : `<button data-a="sleepTab" data-id="${t.id}">Sleep</button>`}
         <button data-a="endTab" data-id="${t.id}" title="Close this tab">Close</button></span></div>`;
   }).join('');
 };
 out.onclick = e => { const b = e.target.closest('[data-a]'); if (b) post(b.dataset.a, {id: +b.dataset.id}); };
 post('tasks');
 setInterval(() => document.hidden || post('tasks'), 2000);
</script>
"#;

const TABS: &str = r#"
<style>
 main { padding:20px 14px 90px; }
 .grid { display:grid; grid-template-columns:repeat(auto-fill,minmax(150px,1fr)); gap:12px; }
 .card { position:relative; border:1px solid var(--line); border-radius:14px; padding:12px; min-height:96px; background:var(--card); display:flex; flex-direction:column; gap:8px; }
 .card.on { border:2px solid var(--accent); }
 .card .t { font-weight:600; display:-webkit-box; -webkit-line-clamp:2; -webkit-box-orient:vertical; overflow:hidden; padding-right:26px; }
 .card .h { color:var(--muted); font-size:12px; white-space:nowrap; overflow:hidden; text-overflow:ellipsis; }
 .card .x { visibility:visible; position:absolute; top:6px; right:6px; }
 .fab { position:fixed; right:20px; bottom:80px; width:56px; height:56px; border-radius:18px; font-size:28px; background:var(--accent); color:var(--bg); border:0; box-shadow:0 4px 14px rgba(0,0,0,.25); }
</style>
<main><h1>Tabs</h1><div class="grid" id="grid"></div></main>
<button class="fab" id="add" title="New tab">+</button>
<script>
 grid.innerHTML = DATA.tabs.map(([title, url], i) => `<div class="card ${i===DATA.active?'on':''}" data-i="${i}">
   <div class="t">${esc(title || host(url) || 'New Tab')}</div><div class="h">${esc(/rushrome/.test(url) ? 'Rushrome' : host(url))}</div>
   <button class="x" data-close="${i}">✕</button></div>`).join('');
 grid.onclick = e => {
   const c = e.target.closest('[data-close]');
   if (c) return post('closeTab', {index: +c.dataset.close});
   const t = e.target.closest('.card'); if (t) post('switchTab', {index: +t.dataset.i});
 };
 add.onclick = () => post('newTab');
</script>
"#;

const OMNIBOX: &str = r#"
<style>
 main { padding:14px 12px; }
 form { display:flex; gap:8px; }
 #q { font-size:17px; padding:12px 18px; }
 #list { margin-top:12px; }
 .row { cursor:pointer; padding:12px 14px; }
 .ic { width:20px; text-align:center; color:var(--muted); flex:none; }
 .main { flex-direction:column; gap:1px !important; align-items:flex-start !important; }
 .row .t { max-width:100%; }
</style>
<main>
 <form id="f"><input id="q" type="search" autocomplete="off" autocapitalize="off" spellcheck="false" enterkeyhint="go"></form>
 <div id="list"></div>
</main>
<script>
 q.placeholder = 'Search ' + DATA.engine + ' or type URL';
 q.value = DATA.current.startsWith('rushrome:') ? '' : DATA.current;
 setTimeout(() => { q.focus(); q.select(); }, 50);
 let items = [];
 const ICONS = {search:'⌕', url:'🌐', history:'↺', bookmark:'★'};
 window.setSuggestions = s => {
   items = s.items;
   list.innerHTML = items.length ? '<div class="list">' + items.map((it, i) => `<div class="row" data-i="${i}"><span class="ic">${ICONS[it.kind]}</span>
     <div class="main"><span class="t">${esc(it.title)}</span><span class="h">${esc(it.detail)}</span></div></div>`).join('') + '</div>' : '';
 };
 q.oninput = () => post('suggest', {q: q.value});
 list.onclick = e => { const r = e.target.closest('[data-i]'); if (r) post('go', {url: items[+r.dataset.i].url}); };
 f.onsubmit = e => { e.preventDefault(); post('go', {input: q.value}); };
</script>
"#;

const NOT_FOUND: &str = r#"<main><h1>Page not found</h1><p>Try <a style="color:var(--accent)" href="rushrome://history">history</a>,
<a style="color:var(--accent)" href="rushrome://bookmarks">bookmarks</a> or <a style="color:var(--accent)" href="rushrome://settings">settings</a>.</p></main>"#;
