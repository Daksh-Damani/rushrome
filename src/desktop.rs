//! Desktop browser (macOS, Windows, Linux).
//!
//! The browser UI (tabs, address bar, bookmarks bar) is a small webview docked
//! at the top of the window; each tab is its own child webview below it, and
//! address bar suggestions are a popup webview laid over the page.

use crate::{
    omnibox::{self, Suggestion},
    pages,
    store::Store,
};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tao::{
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    window::{Theme, Window, WindowBuilder},
};
use wry::{
    dpi::{LogicalPosition, LogicalSize},
    http::Request,
    NewWindowResponse, PageLoadEvent, Rect, WebView, WebViewBuilder,
};

const STRIP_HEIGHT: f64 = 38.0;
const TOOLBAR_HEIGHT: f64 = 42.0;
/// Height of the browser UI (tab strip + toolbar + bookmarks bar 32).
const CHROME_HEIGHT: f64 = STRIP_HEIGHT + TOOLBAR_HEIGHT + 32.0;
const SUGGESTION_ROW: f64 = 38.0;
/// Background tabs beyond this many keep only their URL and title; their
/// webview is destroyed to free memory and recreated when the tab is opened.
const MAX_LIVE_TABS: usize = 6;

#[cfg(target_os = "macos")]
const USER_AGENT: Option<&str> = Some(
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15",
);
#[cfg(not(target_os = "macos"))]
const USER_AGENT: Option<&str> = None;

/// Ctrl-shortcuts for Windows/Linux, which have no app menu. Runs in every
/// page; the actions it can trigger are harmless (new tab, reload, …).
#[cfg(not(target_os = "macos"))]
const SHORTCUTS_JS: &str = r#"(() => { if (window.top !== window) return;
addEventListener('keydown', e => {
  if (!e.ctrlKey || e.altKey || e.metaKey) return;
  const k = (e.shiftKey ? 'shift+' : '') + e.key.toLowerCase();
  if (['t','w','l','r','d','h','j','tab','shift+tab','shift+i','shift+l'].includes(k)) {
    e.preventDefault(); e.stopPropagation();
    window.ipc.postMessage(JSON.stringify({ type: '__shortcut', key: k }));
  }
}, true); })();"#;
#[cfg(target_os = "macos")]
const SHORTCUTS_JS: &str = "";

enum UserEvent {
    Ui(String),
    Popup(String),
    Page { tab: u64, origin: String, body: String },
    Title { tab: u64, title: String },
    Load { tab: u64, finished: bool, url: String },
    OpenInNewTab(String),
    DownloadStarted { url: String, path: String },
    DownloadDone { url: String, path: Option<String>, ok: bool },
    #[cfg(target_os = "macos")]
    Menu(String),
}

struct Tab {
    id: u64,
    /// `None` while the tab is unloaded to save memory.
    view: Option<WebView>,
    title: String,
    url: String,
    loading: bool,
    last_used: u64,
}

struct Browser {
    window: Window,
    #[cfg(target_os = "linux")]
    fixed: gtk::Fixed,
    ui: WebView,
    popup: Option<WebView>,
    popup_ready: bool,
    /// A tab webview was created after the popup, so it would draw on top of it.
    popup_stale: bool,
    /// Address bar position (x, width) for the suggestions popup.
    popup_x: (f64, f64),
    suggestions: Vec<Suggestion>,
    tabs: Vec<Tab>,
    active: u64,
    next_id: u64,
    clock: u64,
    store: Arc<Mutex<Store>>,
    proxy: EventLoopProxy<UserEvent>,
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect {
        position: LogicalPosition::new(x, y).into(),
        size: LogicalSize::new(w.max(0.0), h.max(0.0)).into(),
    }
}

impl Browser {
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
        self.hide_suggestions();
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

    fn create_view(&mut self, id: u64, url: &str) -> Option<WebView> {
        let p = self.proxy.clone();
        let store = self.store.clone();
        let mut builder = WebViewBuilder::new()
            .with_url(url)
            .with_bounds(self.tab_bounds())
            .with_visible(false)
            .with_devtools(true)
            .with_back_forward_navigation_gestures(true)
            .with_initialization_script(SHORTCUTS_JS)
            .with_custom_protocol(pages::SCHEME.into(), move |_id, req| pages::serve(&store, req))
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
                move |url, path| {
                    let path = path.to_string_lossy().into_owned();
                    let _ = p.send_event(UserEvent::DownloadStarted { url, path });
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
                let _ = p.send_event(UserEvent::OpenInNewTab(url));
                NewWindowResponse::Deny
            });
        if let Some(ua) = USER_AGENT {
            builder = builder.with_user_agent(ua);
        }
        match self.attach(builder) {
            Ok(v) => {
                self.popup_stale = true;
                Some(v)
            }
            Err(e) => {
                eprintln!("rushrome: failed to create tab: {e}");
                None
            }
        }
    }

    fn new_tab(&mut self, url: &str) {
        let id = self.next_id;
        self.next_id += 1;
        let Some(view) = self.create_view(id, url) else { return };
        self.tabs.push(Tab {
            id,
            view: Some(view),
            title: String::new(),
            url: url.to_string(),
            loading: true,
            last_used: 0,
        });
        self.activate(id);
    }

    fn activate(&mut self, id: u64) {
        if self.tab(id).is_none() {
            return;
        }
        self.hide_suggestions();
        self.active = id;
        self.clock += 1;
        let clock = self.clock;

        // Reload a tab that was unloaded to save memory.
        if self.tab(id).is_some_and(|t| t.view.is_none()) {
            let url = self.tab(id).unwrap().url.clone();
            let view = self.create_view(id, &url);
            if let Some(t) = self.tab_mut(id) {
                t.loading = view.is_some();
                t.view = view;
            }
        }
        if let Some(t) = self.tab_mut(id) {
            t.last_used = clock;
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

    fn close_tab(&mut self, id: u64) {
        let Some(idx) = self.tabs.iter().position(|t| t.id == id) else { return };
        self.tabs.remove(idx); // dropping the WebView removes it from the window
        if self.tabs.is_empty() {
            self.new_tab(&pages::internal_url("newtab"));
        } else if self.active == id {
            // Like Chrome: go to the most recently used remaining tab.
            let next = self.tabs.iter().max_by_key(|t| t.last_used).map(|t| t.id).unwrap();
            self.activate(next);
        } else {
            self.render();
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

    fn navigate(&mut self, input: &str, new_tab: bool) {
        self.hide_suggestions();
        let url = self.resolve(input);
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

    // ---- address bar suggestions -------------------------------------------------

    fn suggest(&mut self, q: &str, x: f64, w: f64) {
        let s = omnibox::suggest(&self.store.lock().unwrap(), q);
        self.suggestions = s.items.clone();
        self.popup_x = (x, w);
        let mut reply = json!(s);
        reply["q"] = json!(q);
        let _ = self.ui.evaluate_script(&format!("window.setSuggestions && setSuggestions({reply})"));
        if self.suggestions.is_empty() {
            self.hide_suggestions();
        } else {
            self.show_suggestions();
        }
    }

    fn ensure_popup(&mut self) {
        if self.popup.is_some() && !self.popup_stale {
            return;
        }
        self.popup = None;
        self.popup_ready = false;
        let p = self.proxy.clone();
        let builder = WebViewBuilder::new()
            .with_html(include_str!("../ui/popup.html"))
            .with_bounds(rect(0.0, 0.0, 10.0, 10.0))
            .with_visible(false)
            .with_accept_first_mouse(true)
            .with_ipc_handler(move |req: Request<String>| {
                let _ = p.send_event(UserEvent::Popup(req.into_body()));
            });
        self.popup = self.attach(builder).ok();
        self.popup_stale = false;
    }

    fn popup_state(&self) -> String {
        json!({ "items": self.suggestions, "dark": self.is_dark() }).to_string()
    }

    fn show_suggestions(&mut self) {
        self.ensure_popup();
        let Some(popup) = &self.popup else { return };
        let (x, w) = self.popup_x;
        let h = self.suggestions.len() as f64 * SUGGESTION_ROW + 12.0;
        let _ = popup.set_bounds(rect(x, STRIP_HEIGHT + TOOLBAR_HEIGHT - 3.0, w, h));
        if self.popup_ready {
            let _ = popup.evaluate_script(&format!("show({})", self.popup_state()));
        }
        let _ = popup.set_visible(true);
    }

    fn hide_suggestions(&mut self) {
        if let Some(p) = &self.popup {
            let _ = p.set_visible(false);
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
                if let Some(s) = self.suggestions.get(i) {
                    let url = s.url.clone();
                    let _ = self.ui.evaluate_script("window.omniboxDone && omniboxDone()");
                    self.navigate(&url, false);
                }
            }
            _ => {}
        }
    }

    // ---- theme, bookmarks, built-in pages ----------------------------------------

    fn is_dark(&self) -> bool {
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
            "dark" => Some(Theme::Dark),
            "light" => Some(Theme::Light),
            _ => None,
        });
        self.reload_internal_pages();
        self.render();
    }

    fn toggle_theme(&mut self) {
        let dark = self.is_dark();
        {
            let mut s = self.store.lock().unwrap();
            s.settings.theme = if dark { "light" } else { "dark" }.into();
            s.save_settings();
        }
        self.apply_theme();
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
        self.reload_internal_pages();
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
        let state = json!({
            "tabs": self.tabs.iter().map(|t| json!({
                "id": t.id,
                "title": if t.title.is_empty() { pages::display_url(&t.url) } else { t.title.clone() },
                "url": t.url,
                "display": pages::display_url(&t.url),
                "loading": t.loading,
            })).collect::<Vec<_>>(),
            "active": self.active,
            "bookmarked": active.is_some_and(|t| store.is_bookmarked(&t.url)),
            "bookmarks": store.bookmarks.iter().take(30).collect::<Vec<_>>(),
            "engine": store.engine().name,
            "downloads": store.active_downloads(),
            "hasDownloads": !store.downloads.is_empty(),
            "dark": dark,
        });
        drop(store);
        let _ = self.ui.evaluate_script(&format!("window.render && render({state})"));
        let title = match active {
            Some(t) if !t.title.is_empty() => format!("{} - Rushrome", t.title),
            _ => "Rushrome".into(),
        };
        self.window.set_title(&title);
    }

    // ---- downloads ----------------------------------------------------------------

    fn download_path(&self, id: u64) -> Option<String> {
        let store = self.store.lock().unwrap();
        store.downloads.iter().find(|d| d.id == id && d.state == "done").map(|d| d.path.clone())
    }

    // ---- message handling ---------------------------------------------------------

    fn shortcut(&mut self, key: &str) {
        match key {
            "t" => self.new_tab(&pages::internal_url("newtab")),
            "w" => self.close_tab(self.active),
            "l" => self.focus_omnibox(),
            "r" => self.reload(),
            "d" => self.toggle_bookmark(),
            "h" => self.open_page("history"),
            "j" => self.open_page("downloads"),
            "shift+i" => self.toggle_devtools(),
            "shift+l" => self.toggle_theme(),
            "back" => self.eval_active("history.back()"),
            "forward" => self.eval_active("history.forward()"),
            "settings" => self.open_page("settings"),
            "bookmarks" => self.open_page("bookmarks"),
            "tab" => self.cycle_tab(1),
            "shift+tab" => self.cycle_tab(-1),
            _ => {}
        }
    }

    fn handle_ui(&mut self, body: &str) {
        let Ok(msg) = serde_json::from_str::<Value>(body) else { return };
        let id = msg["id"].as_u64().unwrap_or(0);
        match msg["type"].as_str().unwrap_or("") {
            "ready" => self.render(),
            "newTab" => self.new_tab(&pages::internal_url("newtab")),
            "closeTab" => self.close_tab(id),
            "switchTab" => self.activate(id),
            "navigate" => self.navigate(
                msg["input"].as_str().unwrap_or(""),
                msg["newTab"].as_bool().unwrap_or(false),
            ),
            "suggest" => self.suggest(
                msg["q"].as_str().unwrap_or(""),
                msg["x"].as_f64().unwrap_or(0.0),
                msg["w"].as_f64().unwrap_or(400.0),
            ),
            "suggestSel" => {
                if let Some(p) = &self.popup {
                    let _ = p.evaluate_script(&format!("select({})", msg["i"].as_i64().unwrap_or(-1)));
                }
            }
            "suggestHide" => self.hide_suggestions(),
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
        let s = |k: &str| msg[k].as_str().unwrap_or("").to_string();
        match ty {
            "search" => {
                let url = self.resolve(&s("q"));
                if let Some(v) = self.tab(tab).and_then(|t| t.view.as_ref()) {
                    let _ = v.load_url(&url);
                }
                return;
            }
            "openDownload" | "showDownload" => {
                if let Some(path) = self.download_path(msg["id"].as_u64().unwrap_or(0)) {
                    open_path(&path, ty == "showDownload");
                }
                return;
            }
            "clearDownloads" => self.store.lock().unwrap().clear_downloads(),
            "deleteHistory" => self
                .store
                .lock()
                .unwrap()
                .delete_history(&s("url"), msg["visited_at"].as_u64().unwrap_or(0)),
            "clearHistory" => self.store.lock().unwrap().clear_history(),
            "removeBookmark" => self.store.lock().unwrap().remove_bookmark(&s("url")),
            "setEngine" => {
                let mut st = self.store.lock().unwrap();
                st.settings.search_engine = s("key");
                st.save_settings();
            }
            "setTheme" => {
                {
                    let mut st = self.store.lock().unwrap();
                    st.settings.theme = s("value");
                    st.save_settings();
                }
                self.apply_theme();
                return;
            }
            _ => return,
        }
        self.reload_internal_pages();
        self.render();
    }

    fn handle(&mut self, ev: UserEvent) {
        match ev {
            UserEvent::Ui(body) => self.handle_ui(&body),
            UserEvent::Popup(body) => self.handle_popup(&body),
            UserEvent::Page { tab, origin, body } => self.handle_page(tab, &origin, &body),
            #[cfg(target_os = "macos")]
            UserEvent::Menu(id) => self.shortcut(&id),
            UserEvent::OpenInNewTab(url) => self.new_tab(&url),
            UserEvent::Title { tab, title } => {
                let Some(t) = self.tab_mut(tab) else { return };
                t.title = title.clone();
                let url = t.url.clone();
                if url.starts_with("http") {
                    self.store.lock().unwrap().update_title(&url, &title);
                }
                self.render();
            }
            UserEvent::Load { tab, finished, url } => {
                let Some(t) = self.tab_mut(tab) else { return };
                t.loading = !finished;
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
                    if url.starts_with("http") {
                        self.store.lock().unwrap().add_visit(&url, &title);
                    }
                }
                self.render();
            }
            UserEvent::DownloadStarted { url, path } => {
                let name = {
                    let mut st = self.store.lock().unwrap();
                    let id = st.start_download(&url, &path);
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
                self.reload_internal_pages();
                self.render();
            }
            UserEvent::DownloadDone { url, path, ok } => {
                let name = self.store.lock().unwrap().finish_download(&url, path, ok);
                if let Some(name) = name {
                    self.toast(&if ok { format!("Downloaded {name}") } else { format!("Download failed: {name}") });
                }
                self.reload_internal_pages();
                self.render();
            }
        }
    }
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
            std::path::Path::new(path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
        } else {
            path.to_string()
        };
        Command::new("xdg-open").arg(target).spawn()
    };
    if let Err(e) = r {
        eprintln!("rushrome: could not open {path}: {e}");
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
            &item("l", "Open Location…", "CmdOrCtrl+L"),
            &P::separator(),
            &item("w", "Close Tab", "CmdOrCtrl+W"),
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
        ]),
        &sub("View", &[
            &item("r", "Reload Page", "CmdOrCtrl+R"),
            &item("shift+l", "Toggle Dark / Light Mode", "CmdOrCtrl+Shift+L"),
            &P::separator(),
            &item("shift+i", "Developer Tools", "CmdOrCtrl+Alt+I"),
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
        ]),
    ])
    .unwrap();
    menu
}

pub fn run() {
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let mut wb = WindowBuilder::new()
        .with_title("Rushrome")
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
        let icon = tao::window::Icon::from_rgba(
            include_bytes!("../assets/icons/icon-64.rgba").to_vec(),
            64,
            64,
        );
        wb = wb.with_window_icon(icon.ok());
    }
    let window = wb.build(&event_loop).expect("failed to create window");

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

    let ui_builder = {
        let p = proxy.clone();
        let size = window.inner_size().to_logical::<f64>(window.scale_factor());
        WebViewBuilder::new()
            .with_html(include_str!("../ui/chrome.html"))
            .with_initialization_script(format!(
                "window.__PLATFORM = {}; window.__LOGO = {};",
                json!(std::env::consts::OS),
                json!(pages::LOGO)
            ))
            .with_bounds(rect(0.0, 0.0, size.width, CHROME_HEIGHT))
            .with_accept_first_mouse(true)
            .with_devtools(cfg!(debug_assertions))
            .with_hotkeys_zoom(false)
            .with_ipc_handler(move |req: Request<String>| {
                let _ = p.send_event(UserEvent::Ui(req.into_body()));
            })
    };
    #[cfg(target_os = "linux")]
    let ui = {
        use wry::WebViewBuilderExtUnix;
        ui_builder.build_gtk(&fixed).expect("failed to create browser UI")
    };
    #[cfg(not(target_os = "linux"))]
    let ui = ui_builder.build_as_child(&window).expect("failed to create browser UI");

    let mut browser = Browser {
        window,
        #[cfg(target_os = "linux")]
        fixed,
        ui,
        popup: None,
        popup_ready: false,
        popup_stale: true,
        popup_x: (0.0, 0.0),
        suggestions: Vec::new(),
        tabs: Vec::new(),
        active: 0,
        next_id: 1,
        clock: 0,
        store,
        proxy,
    };
    browser.apply_theme();

    // Open URLs passed on the command line, otherwise a new tab page.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        browser.new_tab(&pages::internal_url("newtab"));
    } else {
        for a in args {
            let url = browser.resolve(&a);
            browser.new_tab(&url);
        }
    }

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        #[cfg(target_os = "macos")]
        let _keep_menu_alive = &menu;
        match event {
            Event::WindowEvent { event, .. } => match event {
                WindowEvent::CloseRequested => *control_flow = ControlFlow::Exit,
                WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => browser.layout(),
                WindowEvent::ThemeChanged(_) => browser.render(),
                WindowEvent::Focused(false) => browser.hide_suggestions(),
                _ => {}
            },
            Event::UserEvent(ev) => browser.handle(ev),
            _ => {}
        }
    });
}
