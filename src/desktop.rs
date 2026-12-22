//! Desktop browser (macOS, Windows, Linux).
//!
//! Each window is a [`Browser`]: the browser UI (tabs, address bar, bookmarks
//! bar) is a small webview docked at the top, each tab is its own child webview
//! below it, and address bar suggestions and the ⋮ menu share a popup webview
//! laid over the page. [`App`] owns the windows and everything they share.

use crate::{
    adblock::{self, Blocker},
    native,
    omnibox::{self, Suggestion},
    pages, procmem,
    store::{SessionWindow, Store},
};
use serde_json::{json, Value};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use tao::{
    event::{Event, StartCause, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget},
    window::{Theme, Window, WindowBuilder, WindowId},
};
use wry::{
    dpi::{LogicalPosition, LogicalSize},
    http::Request,
    NewWindowResponse, PageLoadEvent, Rect, WebView, WebViewBuilder,
};

const STRIP_HEIGHT: f64 = 38.0;
const TOOLBAR_HEIGHT: f64 = 42.0;
/// Height of the browser UI (tab strip + toolbar + bookmarks/find bar 32).
const CHROME_HEIGHT: f64 = STRIP_HEIGHT + TOOLBAR_HEIGHT + 32.0;
const SUGGESTION_ROW: f64 = 38.0;
const MENU_ROW: f64 = 32.0;
const MENU_SEPARATOR: f64 = 9.0;
const MENU_WIDTH: f64 = 290.0;
/// Background tabs beyond this many keep only their URL and title; their
/// webview is destroyed to free memory and recreated when the tab is opened.
const MAX_LIVE_TABS: usize = 6;
/// Recently closed tabs kept for "Reopen closed tab".
const MAX_CLOSED: usize = 25;
const ZOOM_LEVELS: &[f64] = &[0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0];
/// How often memory saver looks for tabs to put to sleep.
const SLEEP_CHECK: Duration = Duration::from_secs(60);
/// `true` while the page plays sound or video, also when the tab is muted
/// (memory saver leaves such tabs awake).
const MEDIA_PLAYING_JS: &str =
    "[...document.querySelectorAll('video,audio')].some(m => !m.paused && m.volume > 0 && (!m.muted || m.__rm))";
/// Runs in every page: tells the browser when the page starts or stops
/// playing sound (the tab's speaker icon), and mutes media while the tab is
/// muted. Elements muted by the browser are marked `__rm`.
const MEDIA_JS: &str = r#"(() => { if (window.top !== window || window.__rushMute) return;
let muted = false, last = false, timer = 0;
const all = () => [...document.querySelectorAll('video,audio')];
const audible = () => all().some(m => !m.paused && !m.ended && m.volume > 0 && (!m.muted || m.__rm));
const report = () => { clearTimeout(timer); timer = setTimeout(() => {
  const now = audible();
  if (now !== last) { last = now; window.ipc.postMessage(JSON.stringify({ type: '__audio', on: now })); }
}, 150); };
const apply = m => {
  if (muted && !m.muted) { m.muted = true; m.__rm = true; }
  else if (!muted && m.__rm) { m.muted = false; delete m.__rm; }
};
for (const ev of ['play', 'playing', 'pause', 'ended', 'volumechange', 'emptied'])
  addEventListener(ev, e => { if (ev === 'play' && e.target instanceof HTMLMediaElement) apply(e.target); report(); }, true);
window.__rushMute = on => { muted = on; all().forEach(apply); report(); };
})();"#;
const FIND_JS: &str = include_str!("../ui/find.js");

#[cfg(target_os = "macos")]
const USER_AGENT: Option<&str> = Some(
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15",
);
#[cfg(not(target_os = "macos"))]
const USER_AGENT: Option<&str> = None;

/// Ctrl-shortcuts for Windows/Linux, which have no app menu. Runs in every
/// page and in the browser UI; the actions it can trigger are harmless.
#[cfg(not(target_os = "macos"))]
const SHORTCUTS_JS: &str = r#"(() => { if (window.top !== window) return;
const KEYS = { t:'t', w:'w', l:'l', r:'r', d:'d', h:'h', j:'j', f:'f', g:'g', n:'n', p:'p', 'shift+g':'shift+g',
  1:'1', 2:'2', 3:'3', 4:'4', 5:'5', 6:'6', 7:'7', 8:'8', 9:'9',
  tab:'tab', 'shift+tab':'shift+tab', 'shift+i':'shift+i', 'shift+l':'shift+l', 'shift+t':'shift+t', 'shift+n':'shift+n',
  '=':'zoomin', '+':'zoomin', 'shift++':'zoomin', 'shift+=':'zoomin', '-':'zoomout', 'shift+_':'zoomout', '0':'zoomreset' };
addEventListener('keydown', e => {
  if (!e.ctrlKey || e.altKey || e.metaKey) return;
  const k = KEYS[(e.shiftKey ? 'shift+' : '') + e.key.toLowerCase()];
  if (k) {
    e.preventDefault(); e.stopPropagation();
    window.ipc.postMessage(JSON.stringify({ type: '__shortcut', key: k }));
  }
}, true); })();"#;
#[cfg(target_os = "macos")]
const SHORTCUTS_JS: &str = "";

enum UserEvent {
    Ui(WindowId, String),
    Popup(WindowId, String),
    Page { tab: u64, origin: String, body: String },
    Title { tab: u64, title: String },
    Load { tab: u64, finished: bool, url: String },
    OpenInNewTab { tab: u64, url: String },
    DownloadStarted { tab: u64, url: String, path: String },
    DownloadDone { url: String, path: Option<String>, ok: bool },
    Found { win: WindowId, result: String },
    /// Settings, bookmarks or other shared data changed: refresh every window.
    Changed { theme: bool },
    NewWindow { private: bool },
    CloseWindow(WindowId),
    /// Memory saver's answer for a background tab: `busy` if it plays media.
    SleepTab { tab: u64, busy: bool },
    /// The ad blocker's rules are compiled and can be put into webviews.
    BlockerReady,
    #[cfg(target_os = "macos")]
    Menu(String),
}

/// Tab ids are unique across all windows.
static NEXT_TAB: AtomicU64 = AtomicU64::new(1);

struct Tab {
    id: u64,
    /// `None` while the tab is unloaded to save memory.
    view: Option<WebView>,
    title: String,
    url: String,
    loading: bool,
    last_used: u64,
    /// When the tab was last in front (for memory saver).
    used_at: Instant,
    zoom: f64,
    /// Pinned tabs are small, come first and have no close button.
    pinned: bool,
    /// The page's sound is turned off by the user.
    muted: bool,
    /// The page is playing sound right now (speaker icon).
    audible: bool,
}

#[derive(PartialEq)]
enum PopupMode {
    Suggestions,
    Menu,
}

/// One browser window. Field order matters: webviews are dropped before the
/// window that holds them.
struct Browser {
    tabs: Vec<Tab>,
    popup: Option<WebView>,
    ui: WebView,
    #[cfg(target_os = "linux")]
    fixed: gtk::Fixed,
    window: Window,

    private: bool,
    active: u64,
    clock: u64,
    popup_ready: bool,
    /// A tab webview was created after the popup, so it would draw on top of it.
    popup_stale: bool,
    popup_mode: PopupMode,
    popup_visible: bool,
    popup_rect: Rect,
    suggestions: Vec<Suggestion>,
    /// Reload the active tab once new ad blocker rules are in force.
    reload_on_rules: bool,

    store: Arc<Mutex<Store>>,
    proxy: EventLoopProxy<UserEvent>,
    blocker: Blocker,
    /// URLs of recently closed tabs (shared by normal windows, own for private ones).
    closed: Rc<RefCell<Vec<String>>>,
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect {
        position: LogicalPosition::new(x, y).into(),
        size: LogicalSize::new(w.max(0.0), h.max(0.0)).into(),
    }
}

/// Shortcut label for menus: "⌘T" on macOS, "Ctrl+T" elsewhere.
fn key_label(key: &str) -> String {
    let (shift, k) = match key.strip_prefix("shift+") {
        Some(k) => (true, k),
        None => (false, key),
    };
    let k = match k {
        "zoomin" => "+".into(),
        "zoomout" => "−".into(),
        "zoomreset" => "0".into(),
        "settings" => ",".into(),
        k => k.to_uppercase(),
    };
    if cfg!(target_os = "macos") {
        format!("{}⌘{k}", if shift { "⇧" } else { "" })
    } else {
        format!("Ctrl+{}{k}", if shift { "Shift+" } else { "" })
    }
}

fn host_key(url: &str) -> Option<String> {
    if !url.starts_with("http") || pages::page_of(url).is_some() {
        return None;
    }
    let h = adblock::host_of(url).to_ascii_lowercase();
    let h = h.strip_prefix("www.").unwrap_or(&h).to_string();
    (!h.is_empty()).then_some(h)
}

impl Browser {
    fn new(
        target: &EventLoopWindowTarget<UserEvent>,
        private: bool,
        store: Arc<Mutex<Store>>,
        proxy: EventLoopProxy<UserEvent>,
        blocker: Blocker,
        closed: Rc<RefCell<Vec<String>>>,
    ) -> Option<Self> {
        let mut wb = WindowBuilder::new()
            .with_title(if private { "Private - Rushrome" } else { "Rushrome" })
            .with_inner_size(tao::dpi::LogicalSize::new(1280.0, 820.0))
            .with_min_inner_size(tao::dpi::LogicalSize::new(480.0, 320.0));
        #[cfg(target_os = "macos")]
        {
            use tao::platform::macos::WindowBuilderExtMacOS;
            // Tabs live in the title bar area, like Chrome.
            wb = wb
                .with_titlebar_transparent(true)
                .with_title_hidden(true)
                .with_fullsize_content_view(true);
        }
        #[cfg(not(target_os = "macos"))]
        {
            let icon = tao::window::Icon::from_rgba(include_bytes!("../assets/icons/icon-64.rgba").to_vec(), 64, 64);
            wb = wb.with_window_icon(icon.ok());
        }
        let window = wb
            .build(target)
            .map_err(|e| eprintln!("rushrome: failed to create window: {e}"))
            .ok()?;

        #[cfg(target_os = "linux")]
        let fixed = {
            use gtk::prelude::*;
            use tao::platform::unix::WindowExtUnix;
            let fixed = gtk::Fixed::new();
            let vbox = window.default_vbox().expect("tao window has no gtk box");
            vbox.pack_start(&fixed, true, true, 0);
            fixed.show_all();
            fixed
        };

        let win = window.id();
        let p = proxy.clone();
        let size = window.inner_size().to_logical::<f64>(window.scale_factor());
        let builder = WebViewBuilder::new()
            .with_html(include_str!("../ui/chrome.html"))
            .with_initialization_script(format!(
                "window.__PLATFORM = {}; window.__LOGO = {}; window.__PRIVATE = {};",
                json!(std::env::consts::OS),
                json!(pages::LOGO),
                private
            ))
            .with_initialization_script(SHORTCUTS_JS)
            .with_bounds(rect(0.0, 0.0, size.width, CHROME_HEIGHT))
            .with_accept_first_mouse(true)
            .with_devtools(cfg!(debug_assertions))
            .with_hotkeys_zoom(false)
            .with_ipc_handler(move |req: Request<String>| {
                let _ = p.send_event(UserEvent::Ui(win, req.into_body()));
            });
        #[cfg(target_os = "linux")]
        let ui = {
            use wry::WebViewBuilderExtUnix;
            builder.build_gtk(&fixed)
        };
        #[cfg(not(target_os = "linux"))]
        let ui = builder.build_as_child(&window);
        let ui = ui.map_err(|e| eprintln!("rushrome: failed to create browser UI: {e}")).ok()?;

        let b = Self {
            tabs: Vec::new(),
            popup: None,
            ui,
            #[cfg(target_os = "linux")]
            fixed,
            window,
            private,
            active: 0,
            clock: 0,
            popup_ready: false,
            popup_stale: true,
            popup_mode: PopupMode::Suggestions,
            popup_visible: false,
            popup_rect: rect(0.0, 0.0, 0.0, 0.0),
            suggestions: Vec::new(),
            reload_on_rules: false,
            store,
            proxy,
            blocker,
            closed,
        };
        b.apply_theme();
        Some(b)
    }

    /// Adds a webview to the window as a positioned child.
    fn attach(&self, builder: WebViewBuilder) -> wry::Result<WebView> {
        #[cfg(target_os = "linux")]
        {
            use wry::WebViewBuilderExtUnix;
            builder.build_gtk(&self.fixed)
        }
        #[cfg(not(target_os = "linux"))]
        builder.build_as_child(&self.window)
    }

    fn size(&self) -> LogicalSize<f64> {
        self.window.inner_size().to_logical::<f64>(self.window.scale_factor())
    }

    fn tab_bounds(&self) -> Rect {
        let s = self.size();
        rect(0.0, CHROME_HEIGHT, s.width, s.height - CHROME_HEIGHT)
    }

    fn layout(&mut self) {
        let s = self.size();
        let _ = self.ui.set_bounds(rect(0.0, 0.0, s.width, CHROME_HEIGHT));
        let b = self.tab_bounds();
        for v in self.tabs.iter().filter_map(|t| t.view.as_ref()) {
            let _ = v.set_bounds(b);
        }
        self.hide_popup();
    }

    fn tab(&self, id: u64) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id == id)
    }
    fn tab_mut(&mut self, id: u64) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }
    fn active_tab(&self) -> Option<&Tab> {
        self.tab(self.active)
    }
    fn active_view(&self) -> Option<&WebView> {
        self.active_tab().and_then(|t| t.view.as_ref())
    }

    fn create_view(&mut self, id: u64, url: &str, zoom: f64) -> Option<WebView> {
        let p = self.proxy.clone();
        let store = self.store.clone();
        let private = self.private;
        let mut builder = WebViewBuilder::new()
            .with_bounds(self.tab_bounds())
            .with_visible(false)
            .with_devtools(true)
            .with_incognito(private)
            .with_back_forward_navigation_gestures(true)
            .with_initialization_script(SHORTCUTS_JS)
            .with_initialization_script(MEDIA_JS)
            .with_custom_protocol(pages::SCHEME.into(), {
                let store = store.clone();
                move |_id, req| pages::serve(&store, req)
            })
            .with_ipc_handler({
                let p = p.clone();
                move |req: Request<String>| {
                    let origin = req.uri().to_string();
                    let _ = p.send_event(UserEvent::Page { tab: id, origin, body: req.into_body() });
                }
            })
            .with_document_title_changed_handler({
                let p = p.clone();
                move |title| {
                    let _ = p.send_event(UserEvent::Title { tab: id, title });
                }
            })
            .with_on_page_load_handler({
                let p = p.clone();
                move |ev, url| {
                    let finished = matches!(ev, PageLoadEvent::Finished);
                    let _ = p.send_event(UserEvent::Load { tab: id, finished, url });
                }
            })
            .with_download_started_handler({
                let p = p.clone();
                // wry pre-fills a free file name in the Downloads folder.
                move |url, path: &mut PathBuf| {
                    let (dir, ask) = {
                        let s = store.lock().unwrap();
                        (s.settings.download_dir.clone(), s.settings.ask_download)
                    };
                    if !dir.is_empty() {
                        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        let _ = std::fs::create_dir_all(&dir);
                        *path = native::unique_path(Path::new(&dir), &name);
                    }
                    if ask {
                        match native::save_file(path) {
                            Some(chosen) => *path = chosen,
                            None => return false,
                        }
                    }
                    let path = path.to_string_lossy().into_owned();
                    let _ = p.send_event(UserEvent::DownloadStarted { tab: id, url, path });
                    true
                }
            })
            .with_download_completed_handler({
                let p = p.clone();
                move |url, path, ok| {
                    let path = path.map(|p| p.to_string_lossy().into_owned());
                    let _ = p.send_event(UserEvent::DownloadDone { url, path, ok });
                }
            })
            .with_new_window_req_handler(move |url, _features| {
                let _ = p.send_event(UserEvent::OpenInNewTab { tab: id, url });
                NewWindowResponse::Deny
            });
        if let Some(ua) = USER_AGENT {
            builder = builder.with_user_agent(ua);
        }
        match self.attach(builder) {
            Ok(v) => {
                self.popup_stale = true;
                // Rules first, then the page, so the first load is already filtered.
                self.blocker.attach(&v);
                native::track_downloads(&v);
                if zoom != 1.0 {
                    let _ = v.zoom(zoom);
                }
                let _ = v.load_url(url);
                Some(v)
            }
            Err(e) => {
                eprintln!("rushrome: failed to create tab: {e}");
                None
            }
        }
    }

    /// Adds a tab at the end. Unless `load`, it stays unloaded until opened.
    fn add_tab(&mut self, url: &str, title: &str, load: bool) -> Option<u64> {
        let id = NEXT_TAB.fetch_add(1, Ordering::Relaxed);
        let view = if load { Some(self.create_view(id, url, 1.0)?) } else { None };
        self.tabs.push(Tab {
            id,
            loading: view.is_some(),
            view,
            title: title.to_string(),
            url: url.to_string(),
            last_used: 0,
            used_at: Instant::now(),
            zoom: 1.0,
            pinned: false,
            muted: false,
            audible: false,
        });
        Some(id)
    }

    fn new_tab(&mut self, url: &str) {
        if let Some(id) = self.add_tab(url, "", true) {
            self.activate(id);
        }
    }

    fn activate(&mut self, id: u64) {
        if self.tab(id).is_none() {
            return;
        }
        self.hide_popup();
        if self.active != id {
            let previous = self.active;
            if let Some(t) = self.tab_mut(previous) {
                t.used_at = Instant::now(); // it goes to the background now
            }
            // Find results belong to the tab they were made in.
            if let Some(v) = self.active_view() {
                let _ = v.evaluate_script("window.__rushFind && __rushFind(null)");
            }
            let _ = self.ui.evaluate_script("window.closeFind && closeFind()");
        }
        self.active = id;
        self.clock += 1;
        let clock = self.clock;

        // Reload a tab that was unloaded to save memory.
        if self.tab(id).is_some_and(|t| t.view.is_none()) {
            let (url, zoom) = self.tab(id).map(|t| (t.url.clone(), t.zoom)).unwrap();
            let view = self.create_view(id, &url, zoom);
            if let Some(t) = self.tab_mut(id) {
                t.loading = view.is_some();
                t.view = view;
            }
        }
        if let Some(t) = self.tab_mut(id) {
            t.last_used = clock;
            t.used_at = Instant::now();
        }
        for t in &self.tabs {
            if let Some(v) = &t.view {
                let _ = v.set_visible(t.id == id);
            }
        }
        self.unload_idle_tabs();

        let is_newtab = self
            .active_tab()
            .is_some_and(|t| pages::page_of(&t.url).as_deref() == Some("newtab"));
        if is_newtab {
            self.focus_omnibox();
        } else if let Some(v) = self.active_view() {
            let _ = v.focus();
        }
        self.render();
    }

    fn unload_idle_tabs(&mut self) {
        // A private tab's cookies live only in its webview; keep them.
        if self.private {
            return;
        }
        while self.tabs.iter().filter(|t| t.view.is_some()).count() > MAX_LIVE_TABS {
            let active = self.active;
            let victim = self
                .tabs
                .iter_mut()
                .filter(|t| t.view.is_some() && t.id != active && !t.loading)
                .min_by_key(|t| t.last_used);
            match victim {
                Some(t) => t.view = None,
                None => break,
            }
        }
    }

    /// Memory saver: asks each background tab unused for `mins` minutes
    /// whether it is playing sound or video; quiet ones are put to sleep when
    /// the answer arrives (`UserEvent::SleepTab`).
    fn sleep_idle_tabs(&self, mins: u32) {
        if self.private || mins == 0 {
            return;
        }
        let limit = Duration::from_secs(mins as u64 * 60);
        for t in &self.tabs {
            let Some(view) = &t.view else { continue };
            if t.id == self.active || t.loading || t.audible || t.used_at.elapsed() < limit {
                continue;
            }
            let (p, tab) = (self.proxy.clone(), t.id);
            let _ = view.evaluate_script_with_callback(MEDIA_PLAYING_JS, move |playing| {
                let busy = playing.trim() == "true";
                let _ = p.send_event(UserEvent::SleepTab { tab, busy });
            });
        }
    }

    /// Unloads a background tab; it reloads when opened again.
    fn sleep_tab(&mut self, id: u64) {
        if self.private || id == self.active {
            return;
        }
        if let Some(t) = self.tab_mut(id) {
            if t.view.take().is_some() {
                t.loading = false;
                self.render();
            }
        }
    }

    fn remember_closed(&self, url: &str) {
        if pages::page_of(url).as_deref() == Some("newtab") || url.is_empty() {
            return;
        }
        let mut c = self.closed.borrow_mut();
        c.push(url.to_string());
        if c.len() > MAX_CLOSED {
            c.remove(0);
        }
    }

    fn close_tab(&mut self, id: u64) {
        let Some(idx) = self.tabs.iter().position(|t| t.id == id) else { return };
        let tab = self.tabs.remove(idx); // dropping the WebView removes it from the window
        self.remember_closed(&tab.url);
        drop(tab);
        if self.tabs.is_empty() {
            // Like Chrome: closing the last tab closes the window, and closing
            // the last window quits the browser.
            self.hide_popup();
            let _ = self.proxy.send_event(UserEvent::CloseWindow(self.window.id()));
        } else if self.active == id {
            // Go to the most recently used remaining tab.
            let next = self.tabs.iter().max_by_key(|t| t.last_used).map(|t| t.id).unwrap();
            self.activate(next);
        } else {
            self.render();
        }
    }

    /// Answers the tab hover card: the memory of the process running the tab.
    fn tab_info(&self, id: u64) {
        let Some(tab) = self.tabs.iter().find(|t| t.id == id) else { return };
        let info = match &tab.view {
            None => json!({ "id": id, "asleep": true }),
            Some(view) => match procmem::of_view(view) {
                Some((pid, bytes)) => {
                    let shared = self
                        .tabs
                        .iter()
                        .filter(|t| t.id != id)
                        .filter(|t| t.view.as_ref().and_then(procmem::pid_of) == Some(pid))
                        .count();
                    json!({ "id": id, "mem": procmem::format(bytes), "shared": shared })
                }
                None => json!({ "id": id }),
            },
        };
        let _ = self.ui.evaluate_script(&format!("window.setTabInfo && setTabInfo({info})"));
    }

    fn reopen_closed(&mut self) {
        let url = self.closed.borrow_mut().pop();
        match url {
            Some(u) => self.new_tab(&u),
            None => self.toast("No recently closed tabs"),
        }
    }

    /// Number of pinned tabs (they are always the first ones).
    fn pinned_count(&self) -> usize {
        self.tabs.iter().take_while(|t| t.pinned).count()
    }

    fn move_tab(&mut self, id: u64, to: usize) {
        let Some(from) = self.tabs.iter().position(|t| t.id == id) else { return };
        let tab = self.tabs.remove(from);
        // Pinned tabs stay among the pinned ones, others after them.
        let pinned = self.pinned_count();
        let to = if tab.pinned { to.min(pinned) } else { to.clamp(pinned, self.tabs.len()) };
        self.tabs.insert(to, tab);
        self.render();
    }

    /// Opens `url` in a new tab right after tab `after` and switches to it.
    fn new_tab_after(&mut self, after: u64, url: &str) {
        let Some(id) = self.add_tab(url, "", true) else { return };
        let pos = self.tabs.iter().position(|t| t.id == after).map(|i| i + 1).unwrap_or(self.tabs.len() - 1);
        let pos = pos.max(self.pinned_count());
        let tab = self.tabs.pop().unwrap();
        self.tabs.insert(pos.min(self.tabs.len()), tab);
        self.activate(id);
    }

    fn set_pinned(&mut self, id: u64, pinned: bool) {
        let Some(from) = self.tabs.iter().position(|t| t.id == id) else { return };
        let mut tab = self.tabs.remove(from);
        tab.pinned = pinned;
        // A newly pinned tab goes after the other pinned tabs; an unpinned one
        // right after them.
        let to = self.pinned_count();
        self.tabs.insert(to, tab);
        self.render();
    }

    fn set_muted(&mut self, id: u64, muted: bool) {
        let Some(t) = self.tab_mut(id) else { return };
        t.muted = muted;
        if let Some(v) = &t.view {
            let _ = v.evaluate_script(&format!("window.__rushMute && __rushMute({muted})"));
        }
        self.render();
    }

    /// Closes every tab of the window except `keep` and the pinned tabs
    /// (`right_only`: only the tabs to the right of `keep`).
    fn close_others(&mut self, keep: u64, right_only: bool) {
        let Some(idx) = self.tabs.iter().position(|t| t.id == keep) else { return };
        let victims: Vec<u64> = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(i, t)| t.id != keep && !t.pinned && (!right_only || *i > idx))
            .map(|(_, t)| t.id)
            .collect();
        if victims.contains(&self.active) {
            self.activate(keep);
        }
        for id in victims {
            self.close_tab(id);
        }
    }

    /// Right-click menu of a tab.
    fn show_tab_menu(&mut self, id: u64, x: f64) {
        let Some(t) = self.tab(id) else { return };
        let item = |title: &str, action: &str| Suggestion {
            kind: "menu".into(),
            title: title.into(),
            detail: String::new(),
            url: format!("tab:{action}:{id}"),
        };
        let sep = || Suggestion { kind: "sep".into(), title: String::new(), detail: String::new(), url: String::new() };
        let idx = self.tabs.iter().position(|x| x.id == id).unwrap_or(0);
        let others = self.tabs.iter().any(|x| x.id != id && !x.pinned);
        let right = self.tabs.iter().skip(idx + 1).any(|x| !x.pinned);
        let mut items = vec![
            item("New tab to the right", "newRight"),
            sep(),
            item("Reload", "reload"),
            item("Duplicate", "duplicate"),
            item(if t.pinned { "Unpin" } else { "Pin" }, "pin"),
            item(if t.muted { "Unmute site" } else { "Mute site" }, "mute"),
            sep(),
            item("Close", "close"),
        ];
        if others {
            items.push(item("Close other tabs", "closeOthers"));
        }
        if right {
            items.push(item("Close tabs to the right", "closeRight"));
        }
        items.push(sep());
        items.push(item("Reopen closed tab", "reopen"));
        self.open_menu(items, x, STRIP_HEIGHT - 2.0);
        let _ = self.ui.evaluate_script("window.menuOpen && menuOpen(true, false)");
    }

    fn tab_action(&mut self, action: &str, id: u64) {
        let Some(t) = self.tab(id) else { return };
        let (url, pinned, muted) = (t.url.clone(), t.pinned, t.muted);
        match action {
            "newRight" => self.new_tab_after(id, &pages::internal_url("newtab")),
            "reload" => match self.tab(id).and_then(|t| t.view.as_ref()) {
                Some(v) => {
                    let _ = v.reload();
                }
                None => self.activate(id),
            },
            "duplicate" => self.new_tab_after(id, &url),
            "pin" => self.set_pinned(id, !pinned),
            "mute" => self.set_muted(id, !muted),
            "close" => self.close_tab(id),
            "closeOthers" => self.close_others(id, false),
            "closeRight" => self.close_others(id, true),
            "reopen" => self.reopen_closed(),
            _ => {}
        }
    }

    /// Switches to tab number `n` (1-based); 9 is always the last tab.
    fn select_tab(&mut self, n: usize) {
        let i = if n >= 9 { self.tabs.len().saturating_sub(1) } else { n - 1 };
        if let Some(id) = self.tabs.get(i).map(|t| t.id) {
            self.activate(id);
        }
    }

    fn print(&self) {
        if let Some(v) = self.active_view() {
            native::print(v);
        }
    }

    fn cycle_tab(&mut self, delta: isize) {
        if let Some(idx) = self.tabs.iter().position(|t| t.id == self.active) {
            let n = self.tabs.len() as isize;
            let next = (idx as isize + delta).rem_euclid(n) as usize;
            self.activate(self.tabs[next].id);
        }
    }

    fn focus_omnibox(&self) {
        let _ = self.ui.focus();
        let _ = self.ui.evaluate_script("window.focusOmnibox && focusOmnibox()");
    }

    fn resolve(&self, input: &str) -> String {
        omnibox::resolve(&self.store.lock().unwrap(), input)
    }

    fn navigate_url(&mut self, url: String, new_tab: bool) {
        self.hide_popup();
        if new_tab || self.tabs.is_empty() {
            self.new_tab(&url);
            return;
        }
        if let Some(v) = self.active_view() {
            let _ = v.load_url(&url);
            let _ = v.focus();
        }
        let active = self.active;
        if let Some(t) = self.tab_mut(active) {
            t.url = url;
            t.loading = true;
        }
        self.render();
    }

    fn navigate(&mut self, input: &str, new_tab: bool) {
        let url = self.resolve(input);
        self.navigate_url(url, new_tab);
    }

    // ---- zoom and find --------------------------------------------------------

    fn zoom(&mut self, how: i32) {
        let active = self.active;
        let Some(t) = self.tab_mut(active) else { return };
        let i = ZOOM_LEVELS.iter().position(|z| (*z - t.zoom).abs() < 0.001).unwrap_or(7);
        t.zoom = match how {
            0 => 1.0,
            1 => ZOOM_LEVELS[(i + 1).min(ZOOM_LEVELS.len() - 1)],
            _ => ZOOM_LEVELS[i.saturating_sub(1)],
        };
        if let Some(v) = &t.view {
            let _ = v.zoom(t.zoom);
        }
        self.render();
    }

    fn find(&self, q: &str, step: i64) {
        let Some(v) = self.active_view() else { return };
        let js = format!("{FIND_JS};__rushFind({},{step})", json!(q));
        let (p, win) = (self.proxy.clone(), self.window.id());
        let _ = v.evaluate_script_with_callback(&js, move |result| {
            let _ = p.send_event(UserEvent::Found { win, result });
        });
    }

    fn found(&self, result: &str) {
        // "{n},{i}" possibly wrapped in JSON quotes, depending on the engine.
        let nums: Vec<u64> = result
            .split(',')
            .map(|s| s.chars().filter(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0))
            .collect();
        let (n, i) = (nums.first().copied().unwrap_or(0), nums.get(1).copied().unwrap_or(0));
        let _ = self.ui.evaluate_script(&format!("window.setFound && setFound({n},{i})"));
    }

    fn open_find(&self) {
        let _ = self.ui.focus();
        let _ = self.ui.evaluate_script("window.openFind && openFind()");
    }

    // ---- popup: address bar suggestions and the ⋮ menu -------------------------

    fn suggest(&mut self, q: &str, x: f64, w: f64) {
        let s = omnibox::suggest(&self.store.lock().unwrap(), q);
        self.suggestions = s.items.clone();
        let mut reply = json!(s);
        reply["q"] = json!(q);
        let _ = self.ui.evaluate_script(&format!("window.setSuggestions && setSuggestions({reply})"));
        if self.suggestions.is_empty() {
            self.hide_popup();
        } else {
            let h = self.suggestions.len() as f64 * SUGGESTION_ROW + 12.0;
            self.popup_mode = PopupMode::Suggestions;
            self.popup_rect = rect(x, STRIP_HEIGHT + TOOLBAR_HEIGHT - 3.0, w, h);
            self.show_popup();
        }
    }

    fn menu_items(&self) -> Vec<Suggestion> {
        let item = |title: &str, action: &str, key: &str| Suggestion {
            kind: "menu".into(),
            title: title.into(),
            detail: if key.is_empty() { String::new() } else { key_label(key) },
            url: action.into(),
        };
        let sep = || Suggestion { kind: "sep".into(), title: String::new(), detail: String::new(), url: String::new() };
        let zoom = self.active_tab().map(|t| t.zoom).unwrap_or(1.0);
        let (adblock, allowed, site) = {
            let s = self.store.lock().unwrap();
            let site = self.active_tab().and_then(|t| host_key(&t.url));
            let allowed = site.as_ref().is_some_and(|h| s.settings.adblock_allow.contains(h));
            (s.settings.adblock, allowed, site)
        };
        let mut items = vec![
            item("New tab", "t", "t"),
            item("New window", "n", "n"),
            item("New private window", "shift+n", "shift+n"),
            sep(),
            item("Reopen closed tab", "shift+t", "shift+t"),
            item("History", "h", if cfg!(target_os = "macos") { "y" } else { "h" }),
            item("Downloads", "j", if cfg!(target_os = "macos") { "" } else { "j" }),
            item("Bookmarks", "bookmarks", ""),
            sep(),
            item("Print…", "p", "p"),
            item("Find in page…", "f", "f"),
            item("Zoom in", "zoomin", "zoomin"),
            item("Zoom out", "zoomout", "zoomout"),
            item(&format!("Actual size ({}%)", (zoom * 100.0).round()), "zoomreset", "zoomreset"),
        ];
        if adblock && site.is_some() {
            items.push(sep());
            items.push(item(
                if allowed { "Block ads on this site" } else { "Allow ads on this site" },
                "adblockSite",
                "",
            ));
        }
        items.push(sep());
        items.push(item("Task manager", "tasks", ""));
        items.push(item("Developer tools", "shift+i", if cfg!(target_os = "macos") { "" } else { "shift+i" }));
        items.push(item("Settings", "settings", if cfg!(target_os = "macos") { "settings" } else { "" }));
        items
    }

    fn show_menu(&mut self, right: f64) {
        if self.popup_mode == PopupMode::Menu && self.popup_visible {
            self.hide_popup();
            return;
        }
        let items = self.menu_items();
        self.open_menu(items, (right - MENU_WIDTH).max(4.0), STRIP_HEIGHT + TOOLBAR_HEIGHT - 4.0);
        let _ = self.ui.evaluate_script("window.menuOpen && menuOpen(true)");
    }

    /// Shows `items` as a menu with its top left corner at (x, y).
    fn open_menu(&mut self, items: Vec<Suggestion>, x: f64, y: f64) {
        let h: f64 = items.iter().map(|s| if s.kind == "sep" { MENU_SEPARATOR } else { MENU_ROW }).sum::<f64>() + 12.0;
        let x = x.min(self.size().width - MENU_WIDTH - 4.0).max(4.0);
        self.suggestions = items;
        self.popup_mode = PopupMode::Menu;
        self.popup_rect = rect(x, y, MENU_WIDTH, h);
        self.show_popup();
    }

    fn ensure_popup(&mut self) {
        if self.popup.is_some() && !self.popup_stale {
            return;
        }
        self.popup = None;
        self.popup_ready = false;
        let p = self.proxy.clone();
        let win = self.window.id();
        let builder = WebViewBuilder::new()
            .with_html(include_str!("../ui/popup.html"))
            .with_bounds(rect(0.0, 0.0, 10.0, 10.0))
            .with_visible(false)
            .with_accept_first_mouse(true)
            .with_ipc_handler(move |req: Request<String>| {
                let _ = p.send_event(UserEvent::Popup(win, req.into_body()));
            });
        self.popup = self.attach(builder).ok();
        self.popup_stale = false;
    }

    fn popup_state(&self) -> String {
        json!({
            "items": self.suggestions,
            "dark": self.is_dark(),
            "menu": self.popup_mode == PopupMode::Menu,
        })
        .to_string()
    }

    fn show_popup(&mut self) {
        self.ensure_popup();
        let Some(popup) = &self.popup else { return };
        let _ = popup.set_bounds(self.popup_rect);
        if self.popup_ready {
            let _ = popup.evaluate_script(&format!("show({})", self.popup_state()));
        }
        let _ = popup.set_visible(true);
        self.popup_visible = true;
    }

    fn hide_popup(&mut self) {
        if let Some(p) = &self.popup {
            let _ = p.set_visible(false);
        }
        self.popup_visible = false;
        if self.popup_mode == PopupMode::Menu {
            let _ = self.ui.evaluate_script("window.menuOpen && menuOpen(false)");
        }
        self.suggestions.clear();
    }

    fn handle_popup(&mut self, body: &str) {
        let Ok(msg) = serde_json::from_str::<Value>(body) else { return };
        match msg["type"].as_str().unwrap_or("") {
            "ready" => {
                self.popup_ready = true;
                if !self.suggestions.is_empty() {
                    if let Some(p) = &self.popup {
                        let _ = p.evaluate_script(&format!("show({})", self.popup_state()));
                    }
                }
            }
            "pick" => {
                let i = msg["i"].as_u64().unwrap_or(0) as usize;
                let Some(s) = self.suggestions.get(i) else { return };
                let target = s.url.clone();
                if self.popup_mode == PopupMode::Menu {
                    self.hide_popup();
                    match target.strip_prefix("tab:").and_then(|r| r.split_once(':')) {
                        Some((action, id)) => self.tab_action(action, id.parse().unwrap_or(0)),
                        None => self.shortcut(&target),
                    }
                } else {
                    let _ = self.ui.evaluate_script("window.omniboxDone && omniboxDone()");
                    self.navigate(&target, false);
                }
            }
            _ => {}
        }
    }

    // ---- theme, bookmarks, built-in pages ----------------------------------------

    fn is_dark(&self) -> bool {
        if self.private {
            return true; // private windows are always dark, so they are easy to tell apart
        }
        match self.store.lock().unwrap().settings.theme.as_str() {
            "dark" => true,
            "light" => false,
            _ => self.window.theme() == Theme::Dark,
        }
    }

    fn apply_theme(&self) {
        let theme = self.store.lock().unwrap().settings.theme.clone();
        // The window appearance also drives `prefers-color-scheme` in pages.
        self.window.set_theme(match theme.as_str() {
            _ if self.private => Some(Theme::Dark),
            "dark" => Some(Theme::Dark),
            "light" => Some(Theme::Light),
            _ => None,
        });
        self.render();
    }

    fn toggle_theme(&mut self) {
        let dark = self.is_dark();
        {
            let mut s = self.store.lock().unwrap();
            s.settings.theme = if dark { "light" } else { "dark" }.into();
            s.save_settings();
        }
        let _ = self.proxy.send_event(UserEvent::Changed { theme: true });
    }

    fn reload_internal_pages(&self) {
        for t in &self.tabs {
            if let (Some(v), Some(_)) = (&t.view, pages::page_of(&t.url)) {
                let _ = v.reload();
            }
        }
    }

    fn toggle_bookmark(&mut self) {
        let Some(t) = self.active_tab() else { return };
        if !t.url.starts_with("http") {
            return;
        }
        let (url, title) = (t.url.clone(), t.title.clone());
        let added = self.store.lock().unwrap().toggle_bookmark(&url, &title);
        self.toast(if added { "Bookmark added" } else { "Bookmark removed" });
        let _ = self.proxy.send_event(UserEvent::Changed { theme: false });
    }

    fn toggle_site_adblock(&mut self) {
        let Some(host) = self.active_tab().and_then(|t| host_key(&t.url)) else { return };
        let allowed = {
            let mut s = self.store.lock().unwrap();
            let list = &mut s.settings.adblock_allow;
            let allowed = if let Some(i) = list.iter().position(|h| *h == host) {
                list.remove(i);
                false
            } else {
                list.push(host.clone());
                true
            };
            s.save_settings();
            allowed
        };
        self.toast(&if allowed { format!("Ads allowed on {host}") } else { format!("Ads blocked on {host}") });
        self.reload_on_rules = true;
        update_blocker(&self.store, &self.blocker, &self.proxy);
        self.render();
    }

    fn open_page(&mut self, page: &str) {
        // Reuse a tab already showing that page, like Chrome does.
        let existing = self
            .tabs
            .iter()
            .find(|t| pages::page_of(&t.url).as_deref() == Some(page))
            .map(|t| t.id);
        match existing {
            Some(id) => {
                if let Some(v) = self.tab(id).and_then(|t| t.view.as_ref()) {
                    let _ = v.reload();
                }
                self.activate(id);
            }
            None => self.new_tab(&pages::internal_url(page)),
        }
    }

    fn toggle_devtools(&self) {
        if let Some(v) = self.active_view() {
            if v.is_devtools_open() {
                v.close_devtools();
            } else {
                v.open_devtools();
            }
        }
    }

    fn eval_active(&self, js: &str) {
        if let Some(v) = self.active_view() {
            let _ = v.evaluate_script(js);
        }
    }

    fn reload(&self) {
        if let Some(v) = self.active_view() {
            let _ = v.reload();
        }
    }

    fn toast(&self, text: &str) {
        let _ = self.ui.evaluate_script(&format!("window.toast && toast({})", json!(text)));
    }

    /// Pushes the current state to the browser UI.
    fn render(&self) {
        let dark = self.is_dark();
        let store = self.store.lock().unwrap();
        let active = self.active_tab();
        let site = active.and_then(|t| host_key(&t.url));
        let shield = match &site {
            Some(h) if store.settings.adblock => {
                if store.settings.adblock_allow.contains(h) { "off" } else { "on" }
            }
            _ => "",
        };
        let state = json!({
            "tabs": self.tabs.iter().map(|t| json!({
                "id": t.id,
                "title": if t.title.is_empty() { pages::display_url(&t.url) } else { t.title.clone() },
                "url": t.url,
                "display": pages::display_url(&t.url),
                "loading": t.loading,
                "pinned": t.pinned,
                "muted": t.muted,
                "audible": t.audible,
            })).collect::<Vec<_>>(),
            "active": self.active,
            "bookmarked": active.is_some_and(|t| store.is_bookmarked(&t.url)),
            "bookmarks": store.bookmarks.iter().take(30).collect::<Vec<_>>(),
            "engine": store.engine().name,
            "downloads": store.active_downloads(),
            "dlProgress": download_fraction(&store),
            "hasDownloads": !store.downloads.is_empty(),
            "zoom": active.map(|t| (t.zoom * 100.0).round() as u32).unwrap_or(100),
            "shield": shield,
            "site": site,
            "private": self.private,
            "dark": dark,
        });
        drop(store);
        let _ = self.ui.evaluate_script(&format!("window.render && render({state})"));
        let name = if self.private { "Rushrome Private" } else { "Rushrome" };
        let title = match active {
            Some(t) if !t.title.is_empty() => format!("{} - {name}", t.title),
            _ => name.into(),
        };
        self.window.set_title(&title);
    }

    // ---- downloads ----------------------------------------------------------------

    fn download_path(&self, id: u64) -> Option<String> {
        let store = self.store.lock().unwrap();
        store.downloads.iter().find(|d| d.id == id && d.state == "done").map(|d| d.path.clone())
    }

    /// Sends live progress to built-in downloads pages in this window.
    fn push_progress(&self, progress: &Value) {
        let js = format!("window.setProgress && setProgress({progress})");
        for t in &self.tabs {
            if let (Some(v), Some("downloads")) = (&t.view, pages::page_of(&t.url).as_deref()) {
                let _ = v.evaluate_script(&js);
            }
        }
    }

    // ---- message handling ---------------------------------------------------------

    fn shortcut(&mut self, key: &str) {
        match key {
            "t" => self.new_tab(&pages::internal_url("newtab")),
            "n" => {
                let _ = self.proxy.send_event(UserEvent::NewWindow { private: false });
            }
            "shift+n" => {
                let _ = self.proxy.send_event(UserEvent::NewWindow { private: true });
            }
            "w" => self.close_tab(self.active),
            "shift+t" => self.reopen_closed(),
            "l" => self.focus_omnibox(),
            "r" => self.reload(),
            "d" => self.toggle_bookmark(),
            "f" => self.open_find(),
            "g" => {
                let _ = self.ui.evaluate_script("window.findStep && findStep(1)");
            }
            "shift+g" => {
                let _ = self.ui.evaluate_script("window.findStep && findStep(-1)");
            }
            "zoomin" => self.zoom(1),
            "zoomout" => self.zoom(-1),
            "zoomreset" => self.zoom(0),
            "h" => self.open_page("history"),
            "j" => self.open_page("downloads"),
            "shift+i" => self.toggle_devtools(),
            "shift+l" => self.toggle_theme(),
            "back" => self.eval_active("history.back()"),
            "forward" => self.eval_active("history.forward()"),
            "settings" => self.open_page("settings"),
            "bookmarks" => self.open_page("bookmarks"),
            "tasks" => self.open_page("tasks"),
            "adblockSite" => self.toggle_site_adblock(),
            "tab" => self.cycle_tab(1),
            "shift+tab" => self.cycle_tab(-1),
            "p" => self.print(),
            k if k.len() == 1 && k.as_bytes()[0].is_ascii_digit() && k != "0" => {
                self.select_tab(k.parse().unwrap_or(1));
            }
            _ => {}
        }
    }

    fn handle_ui(&mut self, body: &str) {
        let Ok(msg) = serde_json::from_str::<Value>(body) else { return };
        let id = msg["id"].as_u64().unwrap_or(0);
        let num = |k: &str, d: f64| msg[k].as_f64().unwrap_or(d);
        match msg["type"].as_str().unwrap_or("") {
            "ready" => self.render(),
            "newTab" => self.new_tab(&pages::internal_url("newtab")),
            "closeTab" => self.close_tab(id),
            "tabInfo" => self.tab_info(id),
            "tabMenu" => self.show_tab_menu(id, num("x", 0.0)),
            "toggleMute" => {
                let muted = self.tab(id).is_some_and(|t| t.muted);
                self.set_muted(id, !muted);
            }
            "switchTab" => self.activate(id),
            "moveTab" => self.move_tab(id, num("to", 0.0) as usize),
            "navigate" => self.navigate(
                msg["input"].as_str().unwrap_or(""),
                msg["newTab"].as_bool().unwrap_or(false),
            ),
            "home" => {
                let url = self.store.lock().unwrap().home_url();
                self.navigate_url(url, false);
            }
            "suggest" => self.suggest(msg["q"].as_str().unwrap_or(""), num("x", 0.0), num("w", 400.0)),
            "suggestSel" => {
                if let Some(p) = &self.popup {
                    let _ = p.evaluate_script(&format!("select({})", msg["i"].as_i64().unwrap_or(-1)));
                }
            }
            "suggestHide" | "menuHide" => self.hide_popup(),
            "menu" => self.show_menu(num("right", 0.0)),
            "find" => self.find(msg["q"].as_str().unwrap_or(""), msg["step"].as_i64().unwrap_or(0)),
            "findClose" => {
                self.eval_active("window.__rushFind && __rushFind(null)");
                if let Some(v) = self.active_view() {
                    let _ = v.focus();
                }
            }
            "zoomReset" => self.zoom(0),
            "shield" => self.toggle_site_adblock(),
            "back" => self.eval_active("history.back()"),
            "forward" => self.eval_active("history.forward()"),
            "reload" => self.reload(),
            "toggleBookmark" => self.toggle_bookmark(),
            "toggleTheme" => self.toggle_theme(),
            "openPage" => {
                let page = msg["page"].as_str().unwrap_or("newtab").to_string();
                self.open_page(&page);
            }
            "devtools" => self.toggle_devtools(),
            "minimize" => self.window.set_minimized(true),
            "drag" => {
                let _ = self.window.drag_window();
            }
            "zoom" => self.window.set_maximized(!self.window.is_maximized()),
            "__shortcut" => {
                let key = msg["key"].as_str().unwrap_or("").to_string();
                self.shortcut(&key);
            }
            _ => {}
        }
    }

    /// Messages from pages in tabs. Only built-in pages may change data;
    /// ordinary websites can only trigger keyboard shortcuts.
    fn handle_page(&mut self, tab: u64, origin: &str, body: &str) {
        let Ok(msg) = serde_json::from_str::<Value>(body) else { return };
        let ty = msg["type"].as_str().unwrap_or("");
        if ty == "__audio" {
            let on = msg["on"].as_bool().unwrap_or(false);
            if let Some(t) = self.tab_mut(tab) {
                if t.audible != on {
                    t.audible = on;
                    self.render();
                }
            }
            return;
        }
        if ty == "__shortcut" {
            if tab == self.active {
                let key = msg["key"].as_str().unwrap_or("").to_string();
                self.shortcut(&key);
            }
            return;
        }
        if pages::page_of(origin).is_none() {
            return;
        }
        let s = |k: &str| msg[k].as_str().unwrap_or("").trim().to_string();
        let flag = |k: &str| msg[k].as_bool().unwrap_or(false);
        let mut st = self.store.lock().unwrap();
        match ty {
            "search" => {
                let url = omnibox::resolve(&st, &s("q"));
                drop(st);
                if let Some(v) = self.tab(tab).and_then(|t| t.view.as_ref()) {
                    let _ = v.load_url(&url);
                }
                return;
            }
            "openDownload" | "showDownload" => {
                drop(st);
                if let Some(path) = self.download_path(msg["id"].as_u64().unwrap_or(0)) {
                    open_path(&path, ty == "showDownload");
                }
                return;
            }
            "clearDownloads" => st.clear_downloads(),
            "deleteHistory" => st.delete_history(&s("url"), msg["visited_at"].as_u64().unwrap_or(0)),
            "clearHistory" => st.clear_history(),
            "clearData" => {
                let secs = msg["range"].as_u64().unwrap_or(0);
                st.clear_since(secs, flag("history"), flag("downloads"));
                if flag("cookies") {
                    // The engine can only clear all of it, whatever the range.
                    if let Some(v) = self.tabs.iter().filter_map(|t| t.view.as_ref()).next() {
                        let _ = v.clear_all_browsing_data();
                    }
                }
                drop(st);
                self.toast("Browsing data cleared");
                let _ = self.proxy.send_event(UserEvent::Changed { theme: false });
                return;
            }
            "removeBookmark" => st.remove_bookmark(&s("url")),
            "setEngine" => {
                st.settings.search_engine = s("key");
                st.save_settings();
            }
            "setStartup" => {
                st.settings.startup = s("value");
                st.save_settings();
            }
            "setHomepage" => {
                st.settings.homepage = s("value");
                st.save_settings();
            }
            "setAskDownload" => {
                st.settings.ask_download = flag("value");
                st.save_settings();
            }
            "chooseDownloadDir" | "resetDownloadDir" => {
                if ty == "resetDownloadDir" {
                    st.settings.download_dir.clear();
                } else {
                    let start = match st.settings.download_dir.as_str() {
                        "" => dirs::download_dir().unwrap_or_default(),
                        d => PathBuf::from(d),
                    };
                    drop(st); // the dialog runs a nested event loop
                    let chosen = native::pick_folder(&start);
                    st = self.store.lock().unwrap();
                    match chosen {
                        Some(dir) => st.settings.download_dir = dir.to_string_lossy().into_owned(),
                        None => return,
                    }
                }
                st.save_settings();
            }
            "setSleepTabs" => {
                st.settings.sleep_tabs = msg["value"].as_u64().unwrap_or(30).min(24 * 60) as u32;
                st.save_settings();
                return;
            }
            "setAdblock" | "removeAllow" => {
                if ty == "setAdblock" {
                    st.settings.adblock = flag("value");
                } else {
                    let host = s("host");
                    st.settings.adblock_allow.retain(|h| *h != host);
                }
                st.save_settings();
                drop(st);
                update_blocker(&self.store, &self.blocker, &self.proxy);
                let _ = self.proxy.send_event(UserEvent::Changed { theme: false });
                return;
            }
            "importBookmarks" => {
                let found = crate::import::read(&s("from"));
                let added = found.as_ref().map(|b| st.import_bookmarks(b.clone()));
                drop(st);
                self.toast(&match (found, added) {
                    (None, _) => "Couldn't read that browser's bookmarks".to_string(),
                    (Some(b), Some(0)) if !b.is_empty() => "Those bookmarks are already here".to_string(),
                    (_, Some(1)) => "Imported 1 bookmark".to_string(),
                    (_, n) => format!("Imported {} bookmarks", n.unwrap_or(0)),
                });
                let _ = self.proxy.send_event(UserEvent::Changed { theme: false });
                return;
            }
            "setTheme" => {
                st.settings.theme = s("value");
                st.save_settings();
                drop(st);
                let _ = self.proxy.send_event(UserEvent::Changed { theme: true });
                return;
            }
            _ => return,
        }
        drop(st);
        let _ = self.proxy.send_event(UserEvent::Changed { theme: false });
    }

    fn handle_title(&mut self, tab: u64, title: String) {
        let private = self.private;
        let Some(t) = self.tab_mut(tab) else { return };
        t.title = title.clone();
        let url = t.url.clone();
        if url.starts_with("http") && !private {
            self.store.lock().unwrap().update_title(&url, &title);
        }
        self.render();
    }

    fn handle_load(&mut self, tab: u64, finished: bool, url: String) {
        let private = self.private;
        let Some(t) = self.tab_mut(tab) else { return };
        t.loading = !finished;
        if !finished {
            t.audible = false; // a new page starts silent
        }
        if t.muted {
            if let Some(v) = &t.view {
                let _ = v.evaluate_script("window.__rushMute && __rushMute(true)");
            }
        }
        if !url.is_empty() && url != "about:blank" {
            t.url = url;
        }
        if finished {
            // The view's URL is the source of truth once loading settles (redirects).
            if let Some(u) = t.view.as_ref().and_then(|v| v.url().ok()) {
                if !u.is_empty() && u != "about:blank" {
                    t.url = u;
                }
            }
            let (url, title) = (t.url.clone(), t.title.clone());
            if url.starts_with("http") && !private {
                self.store.lock().unwrap().add_visit(&url, &title);
            }
        }
        self.render();
    }

    fn handle_download_started(&mut self, url: String, path: String) {
        let name = {
            let mut st = self.store.lock().unwrap();
            let id = st.start_download(&url, &path, self.private);
            st.downloads.iter().find(|d| d.id == id).map(|d| d.file_name()).unwrap_or_default()
        };
        // A download doesn't replace the page: put back the URL it really shows.
        for t in self.tabs.iter_mut().filter(|t| t.url == url) {
            if let Some(u) = t.view.as_ref().and_then(|v| v.url().ok()) {
                t.url = u;
            }
            t.loading = false;
        }
        self.toast(&format!("Downloading {name}…"));
    }
}

/// Fraction (0–1) of all running downloads that has arrived, when every
/// download's size is known.
fn download_fraction(store: &Store) -> Option<f64> {
    let (mut got, mut total) = (0u64, 0u64);
    let mut any = false;
    for d in store.downloads.iter().filter(|d| d.state == "active") {
        let (g, t) = native::progress(&d.url)?;
        got += g;
        total += t?;
        any = true;
    }
    (any && total > 0).then(|| (got as f64 / total as f64).min(1.0))
}

/// Recompiles the ad blocker's rules from the settings; `BlockerReady` follows.
fn update_blocker(store: &Arc<Mutex<Store>>, blocker: &Blocker, proxy: &EventLoopProxy<UserEvent>) {
    let (on, allow) = {
        let s = store.lock().unwrap();
        (s.settings.adblock, s.settings.adblock_allow.clone())
    };
    let p = proxy.clone();
    blocker.update(on, allow, move || {
        let _ = p.send_event(UserEvent::BlockerReady);
    });
}

/// Opens a downloaded file, or shows it in the system file manager.
/// Paths only ever come from our own downloads list, never from a page.
fn open_path(path: &str, reveal: bool) {
    use std::process::Command;
    #[cfg(target_os = "macos")]
    let r = if reveal {
        Command::new("open").arg("-R").arg(path).spawn()
    } else {
        Command::new("open").arg(path).spawn()
    };
    #[cfg(target_os = "windows")]
    let r = if reveal {
        Command::new("explorer").arg(format!("/select,{path}")).spawn()
    } else {
        Command::new("explorer").arg(path).spawn()
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let r = {
        let target = if reveal {
            Path::new(path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
        } else {
            path.to_string()
        };
        Command::new("xdg-open").arg(target).spawn()
    };
    if let Err(e) = r {
        eprintln!("rushrome: could not open {path}: {e}");
    }
}

// ---- the app: windows and what they share ------------------------------------------

struct App {
    windows: Vec<Browser>,
    focused: Option<WindowId>,
    store: Arc<Mutex<Store>>,
    proxy: EventLoopProxy<UserEvent>,
    blocker: Blocker,
    closed: Rc<RefCell<Vec<String>>>,
    /// Windows are opened once the ad blocker is ready (or after a timeout).
    started: bool,
    next_tick: Option<Instant>,
    /// Next memory-saver check (once a minute).
    next_sleep_check: Instant,
}

impl App {
    fn open_window(&mut self, target: &EventLoopWindowTarget<UserEvent>, private: bool) -> Option<usize> {
        let closed = if private { Rc::new(RefCell::new(Vec::new())) } else { self.closed.clone() };
        let b = Browser::new(target, private, self.store.clone(), self.proxy.clone(), self.blocker.clone(), closed)?;
        self.focused = Some(b.window.id());
        self.windows.push(b);
        Some(self.windows.len() - 1)
    }

    /// Opens the start-up windows: last session, home page or new tab page.
    fn start(&mut self, target: &EventLoopWindowTarget<UserEvent>) {
        if self.started {
            return;
        }
        self.started = true;
        let (startup, home, session) = {
            let s = self.store.lock().unwrap();
            (s.settings.startup.clone(), s.home_url(), s.last_session.clone())
        };
        let args: Vec<String> = std::env::args().skip(1).collect();
        let restore = startup == "continue" && session.iter().any(|w| !w.tabs.is_empty());
        if restore {
            for w in session.iter().filter(|w| !w.tabs.is_empty()) {
                let Some(i) = self.open_window(target, false) else { continue };
                let b = &mut self.windows[i];
                // Only the active tab loads now; the others load when opened.
                let ids: Vec<u64> = w.tabs.iter().filter_map(|(title, url)| b.add_tab(url, title, false)).collect();
                for (i, id) in ids.iter().enumerate() {
                    if w.pinned.contains(&i) {
                        if let Some(t) = b.tab_mut(*id) {
                            t.pinned = true;
                        }
                    }
                }
                if let Some(id) = ids.get(w.active).or(ids.first()) {
                    b.activate(*id);
                }
            }
        }
        if self.windows.is_empty() {
            if let Some(i) = self.open_window(target, false) {
                if args.is_empty() {
                    let url = if startup == "home" { home } else { pages::internal_url("newtab") };
                    self.windows[i].new_tab(&url);
                }
            }
        }
        // URLs passed on the command line open in the last window.
        if let Some(b) = self.windows.last_mut() {
            for a in &args {
                let url = b.resolve(a);
                b.new_tab(&url);
            }
        }
        if self.windows.is_empty() {
            eprintln!("rushrome: could not open a window");
            std::process::exit(1);
        }
    }

    fn window(&mut self, id: WindowId) -> Option<&mut Browser> {
        self.windows.iter_mut().find(|w| w.window.id() == id)
    }

    /// Messages from the task manager page (`rushrome://tasks`), which sees
    /// the tabs of every window. Returns `false` for anything else.
    fn handle_tasks(&mut self, page_tab: u64, body: &str) -> bool {
        let Ok(msg) = serde_json::from_str::<Value>(body) else { return false };
        let id = msg["id"].as_u64().unwrap_or(0);
        match msg["type"].as_str().unwrap_or("") {
            "tasks" => {}
            "sleepTab" => {
                if let Some(w) = self.window_of_tab(id) {
                    w.sleep_tab(id);
                }
            }
            "endTab" => {
                if let Some(w) = self.window_of_tab(id) {
                    w.close_tab(id);
                }
            }
            "showTab" => {
                if let Some(w) = self.window_of_tab(id) {
                    w.activate(id);
                    w.window.set_focus();
                }
                return true;
            }
            _ => return false,
        }
        let report = self.task_report();
        if let Some(v) = self.window_of_tab(page_tab).and_then(|w| w.tab(page_tab)).and_then(|t| t.view.as_ref()) {
            let _ = v.evaluate_script(&format!("window.setTasks && setTasks({report})"));
        }
        true
    }

    /// Memory of the browser and of every tab, for the task manager page.
    fn task_report(&self) -> Value {
        // Each process is counted once, however many tabs share it.
        let mut counted = std::collections::HashSet::new();
        let mut total = 0u64;
        let mut add = |pid: u32, bytes: u64| -> bool {
            let new = counted.insert(pid);
            if new {
                total += bytes;
            }
            new
        };
        // The browser itself: its own process plus the processes drawing each
        // window's toolbar and drop-down.
        let own = std::process::id();
        let mut browser = procmem::of_pid(own).unwrap_or(0);
        add(own, browser);
        for w in &self.windows {
            for v in std::iter::once(&w.ui).chain(w.popup.as_ref()) {
                if let Some((pid, bytes)) = procmem::of_view(v) {
                    if add(pid, bytes) {
                        browser += bytes;
                    }
                }
            }
        }
        let mut pids: Vec<(u64, u32)> = Vec::new();
        let mut tabs = Vec::new();
        for w in &self.windows {
            for t in &w.tabs {
                let measured = t.view.as_ref().and_then(procmem::of_view);
                if let Some((pid, bytes)) = measured {
                    pids.push((t.id, pid));
                    add(pid, bytes);
                }
                tabs.push(json!({
                    "id": t.id,
                    "title": if t.title.is_empty() { "New Tab".to_string() } else { t.title.clone() },
                    "url": pages::display_url(&t.url),
                    "active": t.id == w.active,
                    "private": w.private,
                    "asleep": t.view.is_none(),
                    "pid": measured.map(|m| m.0),
                    "mem": measured.map(|m| m.1),
                }));
            }
        }
        // Tabs of one site can share a process; say so next to each of them.
        for t in &mut tabs {
            if let Some(pid) = t["pid"].as_u64() {
                let shared = pids.iter().filter(|(id, p)| *p as u64 == pid && Some(*id) != t["id"].as_u64()).count();
                t["shared"] = json!(shared);
            }
        }
        json!({
            "browser": browser,
            "total": total,
            "tabs": tabs,
            "measured": procmem::of_pid(own).is_some(),
        })
    }

    fn window_of_tab(&mut self, tab: u64) -> Option<&mut Browser> {
        self.windows.iter_mut().find(|w| w.tab(tab).is_some())
    }

    fn focused_window(&mut self) -> Option<&mut Browser> {
        let id = self.focused;
        let i = self.windows.iter().position(|w| Some(w.window.id()) == id).unwrap_or(self.windows.len().saturating_sub(1));
        self.windows.get_mut(i)
    }

    /// Closes a window. Returns `true` if it was the last one (time to quit).
    fn close_window(&mut self, id: WindowId) -> bool {
        if self.windows.len() <= 1 {
            return true;
        }
        let Some(i) = self.windows.iter().position(|w| w.window.id() == id) else { return false };
        let w = self.windows.remove(i);
        if !w.private {
            for t in &w.tabs {
                w.remember_closed(&t.url);
            }
        }
        if self.focused == Some(id) {
            self.focused = self.windows.last().map(|w| w.window.id());
        }
        false
    }

    fn save_session(&self) {
        if !self.started {
            return;
        }
        let session: Vec<SessionWindow> = self
            .windows
            .iter()
            .filter(|w| !w.private && !w.tabs.is_empty())
            .map(|w| SessionWindow {
                tabs: w.tabs.iter().map(|t| (t.title.clone(), t.url.clone())).collect(),
                active: w.tabs.iter().position(|t| t.id == w.active).unwrap_or(0),
                pinned: (0..w.pinned_count()).collect(),
            })
            .collect();
        // Keep the last session if only private windows are left.
        if !session.is_empty() {
            self.store.lock().unwrap().save_session(session);
        }
    }

    /// Live download progress, sent twice a second while downloads run.
    fn tick(&mut self) {
        let progress = {
            let st = self.store.lock().unwrap();
            let map: serde_json::Map<String, Value> = st
                .downloads
                .iter()
                .filter(|d| d.state == "active")
                .filter_map(|d| {
                    let (got, total) = native::progress(&d.url)?;
                    Some((d.id.to_string(), json!({ "got": got, "total": total })))
                })
                .collect();
            Value::Object(map)
        };
        for w in &self.windows {
            w.push_progress(&progress);
            w.render();
        }
    }

    fn wants_tick(&self) -> bool {
        !self.started || self.store.lock().unwrap().active_downloads() > 0
    }

    /// Returns `true` when the app should quit.
    fn handle(&mut self, ev: UserEvent, target: &EventLoopWindowTarget<UserEvent>) -> bool {
        match ev {
            UserEvent::Ui(win, body) => {
                if let Some(w) = self.window(win) {
                    w.handle_ui(&body);
                }
            }
            UserEvent::Popup(win, body) => {
                if let Some(w) = self.window(win) {
                    w.handle_popup(&body);
                }
            }
            UserEvent::Found { win, result } => {
                if let Some(w) = self.window(win) {
                    w.found(&result);
                }
            }
            UserEvent::Page { tab, origin, body } => {
                if pages::page_of(&origin).as_deref() == Some("tasks") && self.handle_tasks(tab, &body) {
                    return false;
                }
                if let Some(w) = self.window_of_tab(tab) {
                    w.handle_page(tab, &origin, &body);
                }
            }
            UserEvent::Title { tab, title } => {
                if let Some(w) = self.window_of_tab(tab) {
                    w.handle_title(tab, title);
                }
            }
            UserEvent::Load { tab, finished, url } => {
                if let Some(w) = self.window_of_tab(tab) {
                    w.handle_load(tab, finished, url);
                }
            }
            UserEvent::OpenInNewTab { tab, url } => {
                if let Some(w) = self.window_of_tab(tab) {
                    w.new_tab(&url);
                }
            }
            UserEvent::DownloadStarted { tab, url, path } => {
                if let Some(w) = self.window_of_tab(tab) {
                    w.handle_download_started(url, path);
                } else if let Some(w) = self.focused_window() {
                    w.handle_download_started(url, path);
                }
                self.refresh(false);
            }
            UserEvent::DownloadDone { url, path, ok } => {
                native::forget_download(&url);
                let name = self.store.lock().unwrap().finish_download(&url, path, ok);
                if let (Some(name), Some(w)) = (name, self.focused_window()) {
                    w.toast(&if ok { format!("Downloaded {name}") } else { format!("Download failed: {name}") });
                }
                self.refresh(false);
            }
            UserEvent::Changed { theme } => self.refresh(theme),
            UserEvent::NewWindow { private } => {
                if let Some(i) = self.open_window(target, private) {
                    self.windows[i].new_tab(&pages::internal_url("newtab"));
                }
            }
            UserEvent::SleepTab { tab, busy } => {
                if !busy {
                    if let Some(w) = self.window_of_tab(tab) {
                        w.sleep_tab(tab);
                    }
                }
            }
            UserEvent::CloseWindow(id) => {
                // Sent by close_tab once a window has no tabs left (a tab may
                // have been reopened since, so check again).
                if self.window(id).is_some_and(|w| w.tabs.is_empty()) {
                    if self.windows.len() <= 1 {
                        self.save_session();
                        return true; // that was the last tab of the last window: quit
                    }
                    self.close_window(id);
                }
            }
            UserEvent::BlockerReady => {
                if !self.started {
                    self.start(target);
                } else {
                    for w in &mut self.windows {
                        for v in w.tabs.iter().filter_map(|t| t.view.as_ref()) {
                            self.blocker.apply(v);
                        }
                        if std::mem::take(&mut w.reload_on_rules) {
                            if let Some(v) = w.active_view() {
                                Blocker::reload(v);
                            }
                        }
                    }
                }
            }
            #[cfg(target_os = "macos")]
            UserEvent::Menu(id) => {
                if id == "n" || id == "shift+n" || self.windows.is_empty() {
                    let private = id == "shift+n";
                    if let Some(i) = self.open_window(target, private) {
                        self.windows[i].new_tab(&pages::internal_url("newtab"));
                    }
                } else if let Some(w) = self.focused_window() {
                    w.shortcut(&id);
                }
            }
        }
        false
    }

    /// Shared data changed: update every window.
    fn refresh(&mut self, theme: bool) {
        for w in &self.windows {
            if theme {
                w.apply_theme();
            }
            w.reload_internal_pages();
            w.render();
        }
    }
}

#[cfg(target_os = "macos")]
fn build_menu() -> muda::Menu {
    use muda::{accelerator::Accelerator, Menu, MenuItem, PredefinedMenuItem as P, Submenu};
    let item = |id: &str, text: &str, accel: &str| {
        MenuItem::with_id(id, text, true, accel.parse::<Accelerator>().ok())
    };
    let menu = Menu::new();
    let sub = |title: &str, items: &[&dyn muda::IsMenuItem]| Submenu::with_items(title, true, items).unwrap();
    menu.append_items(&[
        &sub("Rushrome", &[
            &P::about(Some("About Rushrome"), None),
            &P::separator(),
            &item("settings", "Settings…", "CmdOrCtrl+Comma"),
            &P::separator(),
            &P::hide(None),
            &P::hide_others(None),
            &P::separator(),
            &P::quit(None),
        ]),
        &sub("File", &[
            &item("t", "New Tab", "CmdOrCtrl+T"),
            &item("n", "New Window", "CmdOrCtrl+N"),
            &item("shift+n", "New Private Window", "CmdOrCtrl+Shift+N"),
            &item("shift+t", "Reopen Closed Tab", "CmdOrCtrl+Shift+T"),
            &item("l", "Open Location…", "CmdOrCtrl+L"),
            &P::separator(),
            &item("w", "Close Tab", "CmdOrCtrl+W"),
            &P::separator(),
            &item("p", "Print…", "CmdOrCtrl+P"),
            &P::close_window(Some("Close Window")),
        ]),
        &sub("Edit", &[
            &P::undo(None),
            &P::redo(None),
            &P::separator(),
            &P::cut(None),
            &P::copy(None),
            &P::paste(None),
            &P::select_all(None),
            &P::separator(),
            &item("f", "Find…", "CmdOrCtrl+F"),
            &item("g", "Find Next", "CmdOrCtrl+G"),
            &item("shift+g", "Find Previous", "CmdOrCtrl+Shift+G"),
        ]),
        &sub("View", &[
            &item("r", "Reload Page", "CmdOrCtrl+R"),
            &P::separator(),
            &item("zoomin", "Zoom In", "CmdOrCtrl+Equal"),
            &item("zoomout", "Zoom Out", "CmdOrCtrl+Minus"),
            &item("zoomreset", "Actual Size", "CmdOrCtrl+Digit0"),
            &P::separator(),
            &item("shift+l", "Toggle Dark / Light Mode", "CmdOrCtrl+Shift+L"),
            &item("shift+i", "Developer Tools", "CmdOrCtrl+Alt+I"),
            &item("tasks", "Task Manager", ""),
            &P::separator(),
            &P::fullscreen(None),
        ]),
        &sub("History", &[
            &item("back", "Back", "CmdOrCtrl+BracketLeft"),
            &item("forward", "Forward", "CmdOrCtrl+BracketRight"),
            &P::separator(),
            &item("h", "Show Full History", "CmdOrCtrl+Y"),
            &item("j", "Downloads", "CmdOrCtrl+Alt+L"),
        ]),
        &sub("Bookmarks", &[
            &item("d", "Bookmark This Tab", "CmdOrCtrl+D"),
            &item("bookmarks", "Bookmark Manager", "CmdOrCtrl+Alt+B"),
        ]),
        &sub("Window", &[
            &P::minimize(None),
            &P::separator(),
            &item("tab", "Select Next Tab", "Control+Tab"),
            &item("shift+tab", "Select Previous Tab", "Control+Shift+Tab"),
            &P::separator(),
            &item("1", "Select Tab 1", "CmdOrCtrl+1"),
            &item("2", "Select Tab 2", "CmdOrCtrl+2"),
            &item("3", "Select Tab 3", "CmdOrCtrl+3"),
            &item("4", "Select Tab 4", "CmdOrCtrl+4"),
            &item("5", "Select Tab 5", "CmdOrCtrl+5"),
            &item("6", "Select Tab 6", "CmdOrCtrl+6"),
            &item("7", "Select Tab 7", "CmdOrCtrl+7"),
            &item("8", "Select Tab 8", "CmdOrCtrl+8"),
            &item("9", "Select Last Tab", "CmdOrCtrl+9"),
        ]),
    ])
    .unwrap();
    menu
}

pub fn run() {
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    #[cfg(target_os = "macos")]
    let menu = {
        let menu = build_menu();
        menu.init_for_nsapp();
        let p = Mutex::new(proxy.clone());
        muda::MenuEvent::set_event_handler(Some(Arc::new(move |e: muda::MenuEvent| {
            let _ = p.lock().unwrap().send_event(UserEvent::Menu(e.id.0.clone()));
        })));
        menu
    };

    let store = Arc::new(Mutex::new(Store::load()));
    let blocker = Blocker::new();
    let mut app = App {
        windows: Vec::new(),
        focused: None,
        store,
        proxy,
        blocker,
        closed: Rc::new(RefCell::new(Vec::new())),
        started: false,
        next_tick: None,
        next_sleep_check: Instant::now() + SLEEP_CHECK,
    };
    // Compile the ad blocker first; windows open on `BlockerReady`.
    update_blocker(&app.store, &app.blocker, &app.proxy);

    event_loop.run(move |event, target, control_flow| {
        #[cfg(target_os = "macos")]
        let _keep_menu_alive = &menu;
        match event {
            Event::NewEvents(StartCause::Init) => {
                // Don't wait forever for the ad blocker.
                app.next_tick = Some(Instant::now() + Duration::from_secs(2));
            }
            // Timers are checked on every wake-up: when other events keep the
            // loop busy, a deadline can pass without a `ResumeTimeReached`.
            Event::NewEvents(_) => {
                let now = Instant::now();
                // Don't wait forever for the ad blocker (see `Init`).
                if !app.started && app.next_tick.is_some_and(|t| t <= now) {
                    app.start(target);
                }
                if app.next_tick.is_some_and(|t| t <= now) {
                    app.next_tick = None;
                    app.tick();
                }
                if app.next_sleep_check <= Instant::now() {
                    app.next_sleep_check = Instant::now() + SLEEP_CHECK;
                    let mins = app.store.lock().unwrap().settings.sleep_tabs;
                    for w in &app.windows {
                        w.sleep_idle_tabs(mins);
                    }
                }
            }
            Event::WindowEvent { window_id, event, .. } => match event {
                WindowEvent::CloseRequested => {
                    if app.close_window(window_id) {
                        app.save_session();
                        *control_flow = ControlFlow::Exit;
                        return;
                    }
                }
                WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                    if let Some(w) = app.window(window_id) {
                        w.layout();
                    }
                }
                WindowEvent::ThemeChanged(_) => {
                    if let Some(w) = app.window(window_id) {
                        w.render();
                    }
                }
                WindowEvent::Focused(true) => app.focused = Some(window_id),
                WindowEvent::Focused(false) => {
                    if let Some(w) = app.window(window_id) {
                        w.hide_popup();
                    }
                }
                _ => {}
            },
            Event::UserEvent(ev) => {
                if app.handle(ev, target) {
                    *control_flow = ControlFlow::Exit;
                    return;
                }
                app.save_session();
            }
            _ => {}
        }
        if *control_flow == ControlFlow::Exit {
            return;
        }
        // Wake up twice a second while downloads run, to show their progress.
        if app.next_tick.is_none() && app.wants_tick() {
            app.next_tick = Some(Instant::now() + Duration::from_millis(500));
        }
        *control_flow = ControlFlow::WaitUntil(match app.next_tick {
            Some(t) => t.min(app.next_sleep_check),
            None => app.next_sleep_check,
        });
    });
}
