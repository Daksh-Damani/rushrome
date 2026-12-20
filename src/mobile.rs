//! Android browser.
//!
//! wry gives an Android activity exactly one full-screen webview, so this is a
//! lighter design than desktop: one webview, a toolbar injected into each page
//! (ui/mobile_toolbar.js), and tabs kept as a list of URLs that are loaded when
//! switched to. Built-in pages (rushrome://omnibox, tabs, history, …) handle
//! everything that touches private data.

use crate::{omnibox, pages, store::Store};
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
}

/// Built-in pages that are part of the browser UI, not tab content.
fn is_ui_page(url: &str) -> bool {
    matches!(pages::page_of(url).as_deref(), Some("tabs" | "omnibox"))
}

impl Mobile {
    fn push_state(&self) {
        let st = self.store.lock().unwrap();
        let url = st.session_tabs.get(st.session_active).map(|t| t.1.clone()).unwrap_or_default();
        let state = json!({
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

    fn handle_ipc(&mut self, origin: &str, body: &str) {
        let Ok(msg) = serde_json::from_str::<Value>(body) else { return };
        let s = |k: &str| msg[k].as_str().unwrap_or("").to_string();
        let ty = msg["type"].as_str().unwrap_or("");

        // Toolbar actions: allowed from any page, and all harmless.
        match ty {
            "page" => {
                let url = s("url");
                if !is_ui_page(&url) {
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
                        st.session_tabs.remove(i);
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
            "deleteHistory" | "clearHistory" | "removeBookmark" | "setEngine" | "setTheme" | "clearDownloads" => {
                {
                    let mut st = self.store.lock().unwrap();
                    match ty {
                        "deleteHistory" => st.delete_history(&s("url"), msg["visited_at"].as_u64().unwrap_or(0)),
                        "clearHistory" => st.clear_history(),
                        "removeBookmark" => st.remove_bookmark(&s("url")),
                        "clearDownloads" => st.clear_downloads(),
                        "setEngine" => {
                            st.settings.search_engine = s("key");
                            st.save_settings();
                        }
                        _ => {
                            st.settings.theme = s("value");
                            st.save_settings();
                        }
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
    {
        let mut st = store.lock().unwrap();
        st.session_tabs = vec![(String::new(), pages::internal_url("newtab"))];
        st.session_active = 0;
    }

    let view = {
        let store = store.clone();
        let (p1, p2, p3) = (proxy.clone(), proxy.clone(), proxy.clone());
        WebViewBuilder::new()
            .with_url(pages::internal_url("newtab"))
            .with_devtools(true) // inspect with chrome://inspect on a computer
            .with_initialization_script(include_str!("../ui/mobile_toolbar.js"))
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

    let mut app = Mobile { view, store };
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        let _keep_window = &window;
        if let Event::UserEvent(ev) = event {
            app.handle(ev);
        }
    });
}
