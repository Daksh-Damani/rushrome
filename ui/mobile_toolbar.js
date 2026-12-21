// Android browser toolbar, injected into every page (Android webviews can't be
// stacked, so the browser UI has to live inside the page). It sits in a closed
// shadow root and only shows data the page could know anyway (its own URL);
// history-based suggestions live on the separate rushrome://omnibox page.
(() => {
  if (window.top !== window || window.__rushromeToolbar) return;
  window.__rushromeToolbar = true;
  const post = (type, d = {}) => window.ipc.postMessage(JSON.stringify({ type, ...d }));
  const internal = /^(rushrome:|https?:\/\/rushrome\.)/.test(location.href);
  const page = internal ? (location.host.split('.')[1] || location.host) : '';
  if (page === 'omnibox') { post('page', { url: location.href, title: document.title }); return; }

  const ICON = {
    back: '<path d="M19 12H5M12 19l-7-7 7-7"/>',
    reload: '<path d="M21 12a9 9 0 1 1-3-6.7L21 8"/><path d="M21 3v5h-5"/>',
    more: '<circle cx="12" cy="5" r="1.4"/><circle cx="12" cy="12" r="1.4"/><circle cx="12" cy="19" r="1.4"/>',
    lock: '<rect x="5" y="11" width="14" height="10" rx="2"/><path d="M8 11V7a4 4 0 0 1 8 0v4"/>',
    search: '<circle cx="11" cy="11" r="7"/><path d="m20 20-3.5-3.5"/>',
  };
  const svg = k => `<svg viewBox="0 0 24 24">${ICON[k]}</svg>`;

  function init() {
    if (!document.documentElement) return;
    const host = document.createElement('rushrome-toolbar');
    host.style.cssText = 'all:initial;position:fixed;left:0;right:0;bottom:0;z-index:2147483647;';
    const root = host.attachShadow({ mode: 'closed' });
    const label = internal ? (page === 'newtab' ? 'Search or type URL' : 'rushrome://' + page) : location.host;
    root.innerHTML = `<style>
      :host { --bg:#fff; --fg:#1f1f1f; --muted:#5f6368; --pill:#f1f3f4; --line:#dadce0; --accent:#1a73e8; }
      .dark { --bg:#202124; --fg:#e8eaed; --muted:#9aa0a6; --pill:#35363a; --line:#3c4043; --accent:#8ab4f8; }
      * { box-sizing:border-box; font-family:system-ui, Roboto, sans-serif; -webkit-tap-highlight-color:transparent; }
      .wrap { color:var(--fg); }
      .bar { height:56px; display:flex; align-items:center; gap:4px; padding:0 6px calc(env(safe-area-inset-bottom)) 6px;
             background:var(--bg); border-top:1px solid var(--line); transition:transform .2s; }
      .bar.hide { transform:translateY(100%); }
      button { all:unset; display:grid; place-items:center; min-width:44px; height:44px; border-radius:22px; color:var(--fg); }
      button:active { background:var(--pill); }
      svg { width:22px; height:22px; fill:none; stroke:currentColor; stroke-width:2; stroke-linecap:round; stroke-linejoin:round; }
      .pill { flex:1; min-width:0; height:40px; border-radius:20px; background:var(--pill); display:flex; align-items:center; gap:8px; padding:0 14px; font-size:15px; }
      .pill svg { width:16px; height:16px; color:var(--muted); flex:none; }
      .pill span { white-space:nowrap; overflow:hidden; text-overflow:ellipsis; }
      .tabs { font-size:13px; font-weight:700; }
      .tabs b { border:2px solid currentColor; border-radius:6px; min-width:22px; height:22px; display:grid; place-items:center; padding:0 3px; }
      .menu { position:fixed; right:8px; bottom:64px; min-width:230px; background:var(--bg); border-radius:14px; padding:6px 0;
              box-shadow:0 6px 30px rgba(0,0,0,.28); font-size:15px; }
      .menu[hidden] { display:none; }
      .menu .row { all:unset; display:flex; width:100%; box-sizing:border-box; padding:12px 18px; height:auto; border-radius:0; justify-content:flex-start; }
      .menu .row:active { background:var(--pill); }
      .menu hr { border:0; border-top:1px solid var(--line); margin:4px 0; }
      .scrim { position:fixed; inset:0; }
      .scrim[hidden] { display:none; }
      .find { display:none; }
      .finding .bar > :not(.find) { display:none; }
      .finding .find { display:flex; flex:1; align-items:center; gap:2px; min-width:0; }
      .find input { all:unset; flex:1; min-width:0; height:40px; border-radius:20px; background:var(--pill); padding:0 14px; font-size:15px; color:var(--fg); }
      .find .n { color:var(--muted); font-size:13px; padding:0 6px; white-space:nowrap; }
      .find .n.none { color:#d93025; }
    </style>
    <div class="wrap">
      <div class="scrim" hidden></div>
      <div class="menu" hidden>
        <button class="row" data-a="newTab">New tab</button>
        <button class="row" data-a="reopenTab" data-reopen>Reopen closed tab</button>
        <button class="row" data-a="forward">Forward</button>
        <button class="row" data-a="find">Find in page</button>
        <button class="row" data-a="toggleBookmark" data-bm>Bookmark this page</button>
        <hr>
        <button class="row" data-a="open" data-page="bookmarks">Bookmarks</button>
        <button class="row" data-a="open" data-page="history">History</button>
        <button class="row" data-a="open" data-page="downloads">Downloads</button>
        <hr>
        <button class="row" data-a="toggleAds" data-ads>Allow ads on this site</button>
        <button class="row" data-a="toggleTheme" data-theme>Dark mode</button>
        <button class="row" data-a="open" data-page="settings">Settings</button>
      </div>
      <div class="bar">
        <button data-a="back" aria-label="Back">${svg('back')}</button>
        <div class="pill" data-a="omnibox">${svg(location.protocol === 'https:' ? 'lock' : 'search')}<span>${label.replace(/[<>&]/g, '')}</span></div>
        <button data-a="reload" aria-label="Reload">${svg('reload')}</button>
        <button class="tabs" data-a="tabs" aria-label="Tabs"><b>1</b></button>
        <button data-a="menu" aria-label="Menu">${svg('more')}</button>
        <div class="find">
          <input type="search" placeholder="Find in page" enterkeyhint="search">
          <span class="n"></span>
          <button data-f="-1" aria-label="Previous"><svg viewBox="0 0 24 24"><path d="m18 15-6-6-6 6"/></svg></button>
          <button data-f="1" aria-label="Next"><svg viewBox="0 0 24 24"><path d="m6 9 6 6 6-6"/></svg></button>
          <button data-f="x" aria-label="Close find"><svg viewBox="0 0 24 24"><path d="M18 6 6 18M6 6l12 12"/></svg></button>
        </div>
      </div>
    </div>`;
    const $ = s => root.querySelector(s);
    const menu = $('.menu'), scrim = $('.scrim'), bar = $('.bar');
    const closeMenu = () => { menu.hidden = true; scrim.hidden = true; };
    scrim.addEventListener('click', closeMenu);
    // Find in page (window.__rushFind comes from ui/find.js).
    const fin = $('.find input'), fcount = $('.find .n');
    const find = step => {
      if (!window.__rushFind) return;
      const r = JSON.parse(__rushFind(fin.value, step));
      fcount.textContent = fin.value ? (r.n ? `${r.i}/${r.n}` : '0/0') : '';
      fcount.classList.toggle('none', !!fin.value && !r.n);
    };
    let ft;
    fin.addEventListener('input', () => { clearTimeout(ft); ft = setTimeout(() => find(0), 150); });
    fin.addEventListener('keydown', e => { if (e.key === 'Enter') { e.preventDefault(); find(1); } });
    const closeFind = () => { $('.wrap').classList.remove('finding'); window.__rushFind && __rushFind(null); fin.blur(); };
    root.addEventListener('click', e => {
      const f = e.target.closest('[data-f]');
      if (!f) return;
      if (f.dataset.f === 'x') closeFind(); else find(+f.dataset.f);
    });
    root.addEventListener('click', e => {
      const el = e.target.closest('[data-a]');
      if (!el) return;
      const a = el.dataset.a;
      if (a === 'menu') { menu.hidden = !menu.hidden; scrim.hidden = menu.hidden; return; }
      closeMenu();
      if (a === 'find') { $('.wrap').classList.add('finding'); bar.classList.remove('hide'); fin.focus(); if (fin.value) find(0); return; }
      if (a === 'open') post('open', { page: el.dataset.page });
      else post(a);
    });
    document.documentElement.appendChild(host);

    // Keep page content clear of the toolbar, and hide it while scrolling down.
    const spacer = document.createElement('div');
    spacer.style.cssText = 'height:60px;';
    const addSpacer = () => document.body && !spacer.isConnected && document.body.appendChild(spacer);
    addSpacer();
    let lastY = scrollY;
    addEventListener('scroll', () => {
      const y = scrollY;
      if (Math.abs(y - lastY) < 8) return;
      bar.classList.toggle('hide', y > lastY && y > 80 && menu.hidden && !$('.wrap').classList.contains('finding'));
      lastY = y;
    }, { passive: true });

    window.__rushromeState = s => {
      $('.wrap').classList.toggle('dark', !!s.dark);
      $('.tabs b').textContent = s.tabs > 99 ? ':D' : s.tabs;
      $('[data-bm]').textContent = s.bookmarked ? 'Remove bookmark' : 'Bookmark this page';
      $('[data-bm]').style.display = internal ? 'none' : '';
      $('[data-theme]').textContent = s.dark ? 'Light mode' : 'Dark mode';
      $('[data-ads]').style.display = s.ads && !internal ? '' : 'none';
      $('[data-ads]').textContent = s.ads === 'allowed' ? 'Block ads on this site' : 'Allow ads on this site';
      $('[data-reopen]').style.display = s.canReopen ? '' : 'none';
      addSpacer();
    };
    post('page', { url: location.href, title: document.title });
  }
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', init);
  else init();
})();
