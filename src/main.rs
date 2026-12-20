//! Rushrome: a small tabbed web browser written in Rust.
//!
//! Window/event loop: `tao`. Web engine: the system webview via `wry`
//! (WKWebView on macOS, WebView2 on Windows, WebKitGTK on Linux).
//! The browser UI (tabs, address bar, bookmarks bar) is itself a small webview
//! docked at the top of the window; each tab is a separate child webview below it.

mod pages;
mod store;

use muda::{
    accelerator::Accelerator, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu,
};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use store::Store;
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

/// Height of the browser UI (tab strip 38 + toolbar 42 + bookmarks bar 32).
const CHROME_HEIGHT: f64 = 112.0;

#[cfg(target_os = "macos")]
const USER_AGENT: Option<&str> = Some(
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15",
);
#[cfg(not(target_os = "macos"))]
const USER_AGENT: Option<&str> = None;

enum UserEvent {
    /// Message from the browser UI webview.
    Ui(String),
    /// Message from a page loaded in a tab (only honoured for built-in pages).
    Page { tab: u64, origin: String, body: String },
    Title { tab: u64, title: String },
    Load { tab: u64, finished: bool, url: String },
    OpenInNewTab(String),
    Menu(String),
}

struct Tab {
    id: u64,
    view: WebView,
    title: String,
    url: String,
    loading: bool,
}

struct Browser {
    window: Window,
    ui: WebView,
    tabs: Vec<Tab>,
    active: u64,
    next_id: u64,
    store: Arc<Mutex<Store>>,
    proxy: EventLoopProxy<UserEvent>,
}

impl Browser {
    fn logical_size(&self) -> LogicalSize<f64> {
        self.window
            .inner_size()
            .to_logical::<f64>(self.window.scale_factor())
            .into()
    }

    fn ui_bounds(&self) -> Rect {
        let s = self.logical_size();
        Rect {
            position: LogicalPosition::new(0.0, 0.0).into(),
            size: LogicalSize::new(s.width, CHROME_HEIGHT).into(),
        }
    }

    fn tab_bounds(&self) -> Rect {
        let s = self.logical_size();
        Rect {
            position: LogicalPosition::new(0.0, CHROME_HEIGHT).into(),
            size: LogicalSize::new(s.width, (s.height - CHROME_HEIGHT).max(0.0)).into(),
        }
    }

    fn layout(&self) {
        let _ = self.ui.set_bounds(self.ui_bounds());
        let b = self.tab_bounds();
        for t in &self.tabs {
            let _ = t.view.set_bounds(b);
        }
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

    fn new_tab(&mut self, url: &str) {
        let id = self.next_id;
        self.next_id += 1;
        let p = self.proxy.clone();
        let store = self.store.clone();

        let mut builder = WebViewBuilder::new()
            .with_url(url)
            .with_bounds(self.tab_bounds())
            .with_devtools(true)
            .with_back_forward_navigation_gestures(true)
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
            .with_new_window_req_handler(move |url, _features| {
                let _ = p.send_event(UserEvent::OpenInNewTab(url));
                NewWindowResponse::Deny
            });
        if let Some(ua) = USER_AGENT {
            builder = builder.with_user_agent(ua);
        }

        match builder.build_as_child(&self.window) {
            Ok(view) => {
                self.tabs.push(Tab {
                    id,
                    view,
                    title: String::new(),
                    url: url.to_string(),
                    loading: true,
                });
                self.activate(id);
            }
            Err(e) => eprintln!("rushrome: failed to create tab: {e}"),
        }
    }

    fn activate(&mut self, id: u64) {
        if self.tab(id).is_none() {
            return;
        }
        self.active = id;
        for t in &self.tabs {
            let _ = t.view.set_visible(t.id == id);
        }
        let is_newtab = self
            .active_tab()
            .map(|t| pages::page_of(&t.url).as_deref() == Some("newtab"))
            .unwrap_or(false);
        if is_newtab {
            self.focus_omnibox();
        } else if let Some(t) = self.active_tab() {
            let _ = t.view.focus();
        }
        self.render();
    }

    fn close_tab(&mut self, id: u64) {
        let Some(idx) = self.tabs.iter().position(|t| t.id == id) else { return };
        let tab = self.tabs.remove(idx);
        drop(tab); // dropping the WebView removes it from the window
        if self.tabs.is_empty() {
            self.new_tab(&pages::internal_url("newtab"));
            return;
        }
        if self.active == id {
            let next = self.tabs[idx.min(self.tabs.len() - 1)].id;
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

    /// Turns address-bar text into a URL: a URL as typed, a bare host, or a search.
    fn resolve_input(&self, input: &str) -> String {
        let t = input.trim();
        if t.is_empty() {
            return pages::internal_url("newtab");
        }
        if let Some(rest) = t.strip_prefix(&format!("{}://", pages::SCHEME)) {
            let page: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
            return pages::internal_url(&page);
        }
        let has_scheme = ["http://", "https://", "file://", "about:", "data:", "view-source:"]
            .iter()
            .any(|s| t.to_ascii_lowercase().starts_with(s));
        if has_scheme {
            return t.to_string();
        }
        if !t.contains(char::is_whitespace) {
            let lower = t.to_ascii_lowercase();
            if lower.starts_with("localhost") || lower.starts_with("127.0.0.1") {
                return format!("http://{t}");
            }
            if let Ok(u) = url::Url::parse(&format!("https://{t}")) {
                if let Some(host) = u.host_str() {
                    let tld = host.rsplit('.').next().unwrap_or("");
                    let is_ip = host.parse::<std::net::IpAddr>().is_ok();
                    if is_ip || (host.contains('.') && tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic())) {
                        return u.to_string();
                    }
                }
            }
        }
        self.store.lock().unwrap().search_url(t)
    }

    fn navigate(&mut self, input: &str, new_tab: bool) {
        let url = self.resolve_input(input);
        if new_tab || self.tabs.is_empty() {
            self.new_tab(&url);
            return;
        }
        if let Some(t) = self.active_tab() {
            let _ = t.view.load_url(&url);
            let _ = t.view.focus();
        }
        let active = self.active;
        if let Some(t) = self.tab_mut(active) {
            t.url = url;
            t.loading = true;
        }
        self.render();
    }

    fn is_dark(&self) -> bool {
        match self.store.lock().unwrap().settings.theme.as_str() {
            "dark" => true,
            "light" => false,
            _ => self.window.theme() == Theme::Dark,
        }
    }

    fn apply_theme(&self) {
        let theme = self.store.lock().unwrap().settings.theme.clone();
        // Setting the window appearance also flips `prefers-color-scheme` for web content.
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
            if pages::page_of(&t.url).is_some() {
                let _ = t.view.reload();
            }
        }
    }

    fn toggle_bookmark(&mut self) {
        let Some(t) = self.active_tab() else { return };
        if !t.url.starts_with("http") {
            return;
        }
        let (url, title) = (t.url.clone(), t.title.clone());
        self.store.lock().unwrap().toggle_bookmark(&url, &title);
        self.reload_internal_pages();
        self.render();
    }

    fn open_page(&mut self, page: &str) {
        let url = pages::internal_url(page);
        // Reuse an existing tab showing that page, like Chrome does.
        if let Some(id) = self.tabs.iter().find(|t| pages::page_of(&t.url).as_deref() == Some(page)).map(|t| t.id) {
            if let Some(t) = self.tab(id) {
                let _ = t.view.reload();
            }
            self.activate(id);
        } else {
            self.new_tab(&url);
        }
    }

    fn toggle_devtools(&self) {
        if let Some(t) = self.active_tab() {
            if t.view.is_devtools_open() {
                t.view.close_devtools();
            } else {
                t.view.open_devtools();
            }
        }
    }

    fn eval_active(&self, js: &str) {
        if let Some(t) = self.active_tab() {
            let _ = t.view.evaluate_script(js);
        }
    }

    /// Pushes the current state to the browser UI.
    fn render(&self) {
        let store = self.store.lock().unwrap();
        let active = self.active_tab();
        let bookmarked = active.map(|t| store.is_bookmarked(&t.url)).unwrap_or(false);
        let state = json!({
            "tabs": self.tabs.iter().map(|t| json!({
                "id": t.id,
                "title": if t.title.is_empty() { pages::display_url(&t.url) } else { t.title.clone() },
                "url": t.url,
                "display": pages::display_url(&t.url),
                "loading": t.loading,
            })).collect::<Vec<_>>(),
            "active": self.active,
            "bookmarked": bookmarked,
            "bookmarks": store.bookmarks.iter().take(30).collect::<Vec<_>>(),
            "engine": store.engine().name,
            "dark": false, // filled in below (needs the lock released)
        });
        drop(store);
        let mut state = state;
        state["dark"] = json!(self.is_dark());
        let _ = self.ui.evaluate_script(&format!("window.render && render({state})"));

        let title = self
            .active_tab()
            .map(|t| if t.title.is_empty() { "Rushrome".to_string() } else { format!("{} - Rushrome", t.title) })
            .unwrap_or_else(|| "Rushrome".into());
        self.window.set_title(&title);
    }

    fn handle_ui(&mut self, body: &str) {
        let Ok(msg) = serde_json::from_str::<Value>(body) else { return };
        let id = msg["id"].as_u64().unwrap_or(0);
        match msg["type"].as_str().unwrap_or("") {
            "ready" => self.render(),
            "newTab" => self.new_tab(&pages::internal_url("newtab")),
            "closeTab" => self.close_tab(id),
            "closeActive" => self.close_tab(self.active),
            "switchTab" => self.activate(id),
            "navigate" => self.navigate(
                msg["input"].as_str().unwrap_or(""),
                msg["newTab"].as_bool().unwrap_or(false),
            ),
            "back" => self.eval_active("history.back()"),
            "forward" => self.eval_active("history.forward()"),
            "reload" => {
                if let Some(t) = self.active_tab() {
                    let _ = t.view.reload();
                }
            }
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
            _ => {}
        }
    }

    /// Messages from built-in pages. Messages from ordinary websites are ignored.
    fn handle_page(&mut self, tab: u64, origin: &str, body: &str) {
        if pages::page_of(origin).is_none() {
            return;
        }
        let Ok(msg) = serde_json::from_str::<Value>(body) else { return };
        let s = |k: &str| msg[k].as_str().unwrap_or("").to_string();
        match msg["type"].as_str().unwrap_or("") {
            "search" => {
                let url = self.resolve_input(&s("q"));
                if let Some(t) = self.tab(tab) {
                    let _ = t.view.load_url(&url);
                }
                return;
            }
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

    fn handle_menu(&mut self, id: &str) {
        match id {
            "new_tab" => self.new_tab(&pages::internal_url("newtab")),
            "close_tab" => self.close_tab(self.active),
            "open_location" => self.focus_omnibox(),
            "reload" => self.handle_ui(r#"{"type":"reload"}"#),
            "back" => self.eval_active("history.back()"),
            "forward" => self.eval_active("history.forward()"),
            "history" => self.open_page("history"),
            "bookmarks" => self.open_page("bookmarks"),
            "bookmark" => self.toggle_bookmark(),
            "settings" => self.open_page("settings"),
            "theme" => self.toggle_theme(),
            "devtools" => self.toggle_devtools(),
            "next_tab" => self.cycle_tab(1),
            "prev_tab" => self.cycle_tab(-1),
            _ => {}
        }
    }

    fn handle(&mut self, ev: UserEvent) {
        match ev {
            UserEvent::Ui(body) => self.handle_ui(&body),
            UserEvent::Page { tab, origin, body } => self.handle_page(tab, &origin, &body),
            UserEvent::Menu(id) => self.handle_menu(&id),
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
                    t.url = url.clone();
                }
                // The view's URL is the source of truth once loading settles (covers redirects).
                if finished {
                    if let Ok(u) = t.view.url() {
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
        }
    }
}

fn item(id: &str, text: &str, accel: Option<&str>) -> MenuItem {
    let accel = accel.and_then(|a| a.parse::<Accelerator>().ok());
    MenuItem::with_id(id, text, true, accel)
}

fn build_menu() -> Menu {
    let menu = Menu::new();
    #[cfg(target_os = "macos")]
    {
        let app = Submenu::with_items(
            "Rushrome",
            true,
            &[
                &PredefinedMenuItem::about(Some("About Rushrome"), None),
                &PredefinedMenuItem::separator(),
                &item("settings", "Settings…", Some("CmdOrCtrl+Comma")),
                &PredefinedMenuItem::separator(),
                &PredefinedMenuItem::hide(None),
                &PredefinedMenuItem::hide_others(None),
                &PredefinedMenuItem::separator(),
                &PredefinedMenuItem::quit(None),
            ],
        )
        .unwrap();
        menu.append(&app).unwrap();
    }
    let file = Submenu::with_items(
        "File",
        true,
        &[
            &item("new_tab", "New Tab", Some("CmdOrCtrl+T")),
            &item("open_location", "Open Location…", Some("CmdOrCtrl+L")),
            &PredefinedMenuItem::separator(),
            &item("close_tab", "Close Tab", Some("CmdOrCtrl+W")),
            &PredefinedMenuItem::close_window(Some("Close Window")),
        ],
    )
    .unwrap();
    let edit = Submenu::with_items(
        "Edit",
        true,
        &[
            &PredefinedMenuItem::undo(None),
            &PredefinedMenuItem::redo(None),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::cut(None),
            &PredefinedMenuItem::copy(None),
            &PredefinedMenuItem::paste(None),
            &PredefinedMenuItem::select_all(None),
        ],
    )
    .unwrap();
    let view = Submenu::with_items(
        "View",
        true,
        &[
            &item("reload", "Reload Page", Some("CmdOrCtrl+R")),
            &item("theme", "Toggle Dark / Light Mode", Some("CmdOrCtrl+Shift+L")),
            &PredefinedMenuItem::separator(),
            &item("devtools", "Developer Tools", Some("CmdOrCtrl+Alt+I")),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::fullscreen(None),
        ],
    )
    .unwrap();
    let history = Submenu::with_items(
        "History",
        true,
        &[
            &item("back", "Back", Some("CmdOrCtrl+BracketLeft")),
            &item("forward", "Forward", Some("CmdOrCtrl+BracketRight")),
            &PredefinedMenuItem::separator(),
            &item("history", "Show Full History", Some("CmdOrCtrl+Y")),
        ],
    )
    .unwrap();
    let bookmarks = Submenu::with_items(
        "Bookmarks",
        true,
        &[
            &item("bookmark", "Bookmark This Tab", Some("CmdOrCtrl+D")),
            &item("bookmarks", "Bookmark Manager", Some("CmdOrCtrl+Alt+B")),
        ],
    )
    .unwrap();
    let window = Submenu::with_items(
        "Window",
        true,
        &[
            &PredefinedMenuItem::minimize(None),
            &PredefinedMenuItem::separator(),
            &item("next_tab", "Select Next Tab", Some("Control+Tab")),
            &item("prev_tab", "Select Previous Tab", Some("Control+Shift+Tab")),
        ],
    )
    .unwrap();
    menu.append_items(&[&file, &edit, &view, &history, &bookmarks, &window])
        .unwrap();
    menu
}

fn main() -> wry::Result<()> {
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
    let window = wb.build(&event_loop).expect("failed to create window");

    let menu = build_menu();
    #[cfg(target_os = "macos")]
    menu.init_for_nsapp();
    {
        let p = Mutex::new(proxy.clone());
        MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
            let _ = p.lock().unwrap().send_event(UserEvent::Menu(e.id.0.clone()));
        })));
    }

    let store = Arc::new(Mutex::new(Store::load()));

    let ui = {
        let p = proxy.clone();
        let size = window.inner_size().to_logical::<f64>(window.scale_factor());
        WebViewBuilder::new()
            .with_html(include_str!("../ui/chrome.html"))
            .with_initialization_script(format!("window.__PLATFORM = '{}';", std::env::consts::OS))
            .with_bounds(Rect {
                position: LogicalPosition::new(0.0, 0.0).into(),
                size: LogicalSize::new(size.width, CHROME_HEIGHT).into(),
            })
            .with_accept_first_mouse(true)
            .with_devtools(cfg!(debug_assertions))
            .with_hotkeys_zoom(false)
            .with_ipc_handler(move |req: Request<String>| {
                let _ = p.send_event(UserEvent::Ui(req.into_body()));
            })
            .build_as_child(&window)?
    };

    let mut browser = Browser {
        window,
        ui,
        tabs: Vec::new(),
        active: 0,
        next_id: 1,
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
            let url = browser.resolve_input(&a);
            browser.new_tab(&url);
        }
    }

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        let _keep_menu_alive = &menu;
        match event {
            Event::WindowEvent { event, .. } => match event {
                WindowEvent::CloseRequested => *control_flow = ControlFlow::Exit,
                WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => browser.layout(),
                WindowEvent::ThemeChanged(_) => browser.render(),
                _ => {}
            },
            Event::UserEvent(ev) => browser.handle(ev),
            _ => {}
        }
    });
}
