//! Android browser.
//!
//! wry gives an Android activity exactly one full-screen webview, so this is a
//! lighter design than desktop: one webview, a toolbar injected into each page
//! (ui/mobile_toolbar.js), and tabs kept as a list of URLs that are loaded when
//! switched to. Built-in pages (rushrome://omnibox, tabs, history, …) handle
//! everything that touches private data.

use crate::{
    omnibox, pages,
    store::{SessionWindow, Store},
};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tao::{
    event::Event,
    event_loop::{ControlFlow, EventLoopBuilder},
    window::WindowBuilder,
};
use wry::{http::Request, PageLoadEvent, WebView, WebViewBuilder};

enum UserEvent {
    Ipc { origin: String, body: String },
    Title(String),
    Loaded(String),
}

struct Mobile {
    view: WebView,
    store: Arc<Mutex<Store>>,
    /// URLs of recently closed tabs, for "Reopen closed tab".
    closed: Vec<String>,
}

/// Built-in pages that are part of the browser UI, not tab content.
fn is_ui_page(url: &str) -> bool {
    matches!(pages::page_of(url).as_deref(), Some("tabs" | "omnibox"))
}

impl Mobile {
    fn push_state(&self) {
        let st = self.store.lock().unwrap();
        let url = st.session_tabs.get(st.session_active).map(|t| t.1.clone()).unwrap_or_default();
        let host = url::Url::parse(&url).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_default();
        let host = host.strip_prefix("www.").unwrap_or(&host);
        let state = json!({
            "ads": if !url.starts_with("http") || pages::page_of(&url).is_some() || !st.settings.adblock { "" }
                   else if st.settings.adblock_allow.iter().any(|h| h == host) { "allowed" } else { "blocked" },
            "canReopen": !self.closed.is_empty(),
            "tabs": st.session_tabs.len(),
            "bookmarked": st.is_bookmarked(&url),
            "dark": st.settings.theme == "dark",
        });
        drop(st);
        let _ = self.view.evaluate_script(&format!("window.__rushromeState && __rushromeState({state})"));
    }

    /// Loads `url`, replacing the current history entry when leaving a UI page
    /// (so Back from a site doesn't land on the address or tab page).
    fn load(&self, url: &str, replace: bool) {
        if replace && url.starts_with("http") && pages::page_of(url).is_none() {
            let _ = self.view.evaluate_script(&format!("location.replace({})", json!(url)));
        } else {
            let _ = self.view.load_url(url);
        }
    }

    fn current_url(&self) -> String {
        let st = self.store.lock().unwrap();
        st.session_tabs.get(st.session_active).map(|t| t.1.clone()).unwrap_or_default()
    }

    fn new_tab(&self) {
        let url = pages::internal_url("newtab");
        {
            let mut st = self.store.lock().unwrap();
            st.session_tabs.push((String::new(), url.clone()));
            st.session_active = st.session_tabs.len() - 1;
        }
        self.load(&url, false);
    }

    /// Saves the open tabs so they can be restored at the next start.
    fn save_session(&self) {
        let mut st = self.store.lock().unwrap();
        let w = SessionWindow { tabs: st.session_tabs.clone(), active: st.session_active, pinned: Vec::new() };
        st.save_session(vec![w]);
    }

    fn reopen_closed(&mut self) {
        let Some(url) = self.closed.pop() else { return };
        {
            let mut st = self.store.lock().unwrap();
            st.session_tabs.push((String::new(), url.clone()));
            st.session_active = st.session_tabs.len() - 1;
        }
        self.load(&url, false);
    }

    fn handle_ipc(&mut self, origin: &str, body: &str) {
        let Ok(msg) = serde_json::from_str::<Value>(body) else { return };
        let s = |k: &str| msg[k].as_str().unwrap_or("").to_string();
        let ty = msg["type"].as_str().unwrap_or("");

        // Toolbar actions: allowed from any page, and all harmless.
        match ty {
            "page" => {
                let url = s("url");
                // Skip the engine's own error pages; keep the address that failed.
                if !is_ui_page(&url) && !url.starts_with("chrome-error:") && !url.starts_with("about:") {
                    let mut st = self.store.lock().unwrap();
                    let i = st.session_active;
                    if let Some(t) = st.session_tabs.get_mut(i) {
                        t.1 = url;
                        if !s("title").is_empty() {
                            t.0 = s("title");
                        }
                    }
                }
                self.push_state();
                return;
            }
            "back" => {
                let _ = self.view.evaluate_script("history.back()");
                return;
            }
            "forward" => {
                let _ = self.view.evaluate_script("history.forward()");
                return;
            }
            "reload" => {
                let _ = self.view.reload();
                return;
            }
            "newTab" => return self.new_tab(),
            "reopenTab" => return self.reopen_closed(),
            "omnibox" | "tabs" => return self.load(&pages::internal_url(ty), false),
            "open" => {
                let page = s("page");
                if matches!(page.as_str(), "bookmarks" | "history" | "downloads" | "settings") {
                    self.load(&pages::internal_url(&page), false);
                }
                return;
            }
            "toggleBookmark" => {
                let url = self.current_url();
                if url.starts_with("http") {
                    let mut st = self.store.lock().unwrap();
                    let title = st.session_tabs.get(st.session_active).map(|t| t.0.clone()).unwrap_or_default();
                    st.toggle_bookmark(&url, &title);
                }
                self.push_state();
                return;
            }
            "toggleAds" => {
                let url = self.current_url();
                if let Some(host) = url::Url::parse(&url).ok().and_then(|u| u.host_str().map(str::to_string)) {
                    let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
                    let mut st = self.store.lock().unwrap();
                    let list = &mut st.settings.adblock_allow;
                    if let Some(i) = list.iter().position(|h| *h == host) {
                        list.remove(i);
                    } else {
                        list.push(host);
                    }
                    st.save_settings();
                }
                let _ = self.view.reload();
                return;
            }
            "toggleTheme" => {
                {
                    let mut st = self.store.lock().unwrap();
                    st.settings.theme = if st.settings.theme == "dark" { "light" } else { "dark" }.into();
                    st.save_settings();
                }
                if pages::page_of(origin).is_some() {
                    let _ = self.view.reload();
                }
                self.push_state();
                return;
            }
            _ => {}
        }

        // Everything else changes data or reads history: built-in pages only.
        if pages::page_of(origin).is_none() {
            return;
        }
        match ty {
            "suggest" => {
                let sug = omnibox::suggest(&self.store.lock().unwrap(), &s("q"));
                let _ = self.view.evaluate_script(&format!("window.setSuggestions && setSuggestions({})", json!(sug)));
            }
            "go" | "search" => {
                let url = if msg["url"].is_string() {
                    s("url")
                } else {
                    let input = if ty == "search" { s("q") } else { s("input") };
                    omnibox::resolve(&self.store.lock().unwrap(), &input)
                };
                self.load(&url, ty == "go");
            }
            "switchTab" => {
                let i = msg["index"].as_u64().unwrap_or(0) as usize;
                let url = {
                    let mut st = self.store.lock().unwrap();
                    if i >= st.session_tabs.len() {
                        return;
                    }
                    st.session_active = i;
                    st.session_tabs[i].1.clone()
                };
                self.load(&url, true);
            }
            "closeTab" => {
                {
                    let mut st = self.store.lock().unwrap();
                    let i = msg["index"].as_u64().unwrap_or(0) as usize;
                    if i < st.session_tabs.len() {
                        let (_, url) = st.session_tabs.remove(i);
                        if pages::page_of(&url).is_none() {
                            self.closed.push(url);
                            if self.closed.len() > 25 {
                                self.closed.remove(0);
                            }
                        }
                        if st.session_tabs.is_empty() {
                            st.session_tabs.push((String::new(), pages::internal_url("newtab")));
                        }
                        if st.session_active >= i && st.session_active > 0 {
                            st.session_active -= 1;
                        }
                    }
                }
                let _ = self.view.reload();
            }
            "deleteHistory" | "clearHistory" | "removeBookmark" | "setEngine" | "setTheme" | "clearDownloads"
            | "setStartup" | "setHomepage" | "setAdblock" | "removeAllow" | "clearData" => {
                {
                    let mut st = self.store.lock().unwrap();
                    match ty {
                        "setStartup" => st.settings.startup = s("value"),
                        "setHomepage" => st.settings.homepage = s("value").trim().to_string(),
                        // MainActivity's AdBlockClient picks these up from settings.json.
                        "setAdblock" => st.settings.adblock = msg["value"].as_bool().unwrap_or(true),
                        "removeAllow" => {
                            let host = s("host");
                            st.settings.adblock_allow.retain(|h| *h != host);
                        }
                        "clearData" => {
                            let flag = |k: &str| msg[k].as_bool().unwrap_or(false);
                            st.clear_since(msg["range"].as_u64().unwrap_or(0), flag("history"), false);
                            if flag("cookies") {
                                let _ = self.view.clear_all_browsing_data();
                            }
                        }
                        "deleteHistory" => st.delete_history(&s("url"), msg["visited_at"].as_u64().unwrap_or(0)),
                        "clearHistory" => st.clear_history(),
                        "removeBookmark" => st.remove_bookmark(&s("url")),
                        "clearDownloads" => st.clear_downloads(),
                        "setEngine" => {
                            st.settings.search_engine = s("key");
                            st.save_settings();
                        }
                        _ => st.settings.theme = s("value"),
                    }
                    if ty.starts_with("set") || ty == "removeAllow" {
                        st.save_settings();
                    }
                }
                let _ = self.view.reload();
            }
            _ => {}
        }
    }

    fn handle(&mut self, ev: UserEvent) {
        match ev {
            UserEvent::Ipc { origin, body } => self.handle_ipc(&origin, &body),
            UserEvent::Title(title) => {
                let url = self.current_url();
                if url.starts_with("http") {
                    self.store.lock().unwrap().update_title(&url, &title);
                }
            }
            UserEvent::Loaded(url) => {
                if url.starts_with("http") && pages::page_of(&url).is_none() {
                    self.store.lock().unwrap().add_visit(&url, "");
                }
                self.push_state();
            }
        }
    }
}

pub fn run() {
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let window = WindowBuilder::new().build(&event_loop).expect("failed to create window");

    let store = Arc::new(Mutex::new(Store::load()));
    let start_url = {
        let mut st = store.lock().unwrap();
        let last = st.last_session.first().cloned().unwrap_or_default();
        if st.settings.startup == "continue" && !last.tabs.is_empty() {
            st.session_active = last.active.min(last.tabs.len() - 1);
            st.session_tabs = last.tabs;
        } else {
            let url = if st.settings.startup == "home" { st.home_url() } else { pages::internal_url("newtab") };
            st.session_tabs = vec![(String::new(), url)];
            st.session_active = 0;
        }
        st.session_tabs[st.session_active].1.clone()
    };

    let view = {
        let store = store.clone();
        let (p1, p2, p3) = (proxy.clone(), proxy.clone(), proxy.clone());
        WebViewBuilder::new()
            .with_url(start_url)
            .with_devtools(true) // inspect with chrome://inspect on a computer
            .with_initialization_script(concat!(include_str!("../ui/find.js"), "\n", include_str!("../ui/mobile_toolbar.js")))
            .with_custom_protocol(pages::SCHEME.into(), move |_id, req| pages::serve(&store, req))
            .with_ipc_handler(move |req: Request<String>| {
                let origin = req.uri().to_string();
                let _ = p1.send_event(UserEvent::Ipc { origin, body: req.into_body() });
            })
            .with_document_title_changed_handler(move |t| {
                let _ = p2.send_event(UserEvent::Title(t));
            })
            .with_on_page_load_handler(move |ev, url| {
                if matches!(ev, PageLoadEvent::Finished) {
                    let _ = p3.send_event(UserEvent::Loaded(url));
                }
            })
            .build(&window)
            .expect("failed to create webview")
    };

    let mut app = Mobile { view, store, closed: Vec::new() };
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        let _keep_window = &window;
        if let Event::UserEvent(ev) = event {
            app.handle(ev);
            app.save_session();
        }
    });
}
