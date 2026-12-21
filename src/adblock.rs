//! Ad and tracker blocking.
//!
//! One domain list (assets/adblock/blocklist.txt), enforced with each engine's
//! own native mechanism so blocking costs almost nothing at runtime:
//! - macOS: a compiled WebKit content rule list (same as Safari content blockers)
//! - Linux: a WebKitGTK user content filter (same rule format)
//! - Windows: a WebView2 request filter that answers matching requests with 403
//! - Android: the Kotlin `WebViewClient` wrapper in MainActivity.kt
//!
//! Requests are blocked only when a *different* site loads them (third-party),
//! and never on sites the user has allowed.

#![cfg_attr(target_os = "android", allow(dead_code))]

pub const LIST: &str = include_str!("../assets/adblock/blocklist.txt");

pub fn domains() -> impl Iterator<Item = &'static str> {
    LIST.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'))
}

/// `host` is `domain` or one of its subdomains.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn host_matches(host: &str, domain: &str) -> bool {
    let (h, d) = (host.as_bytes(), domain.as_bytes());
    h.eq_ignore_ascii_case(d)
        || (h.len() > d.len()
            && h[h.len() - d.len() - 1] == b'.'
            && h[h.len() - d.len()..].eq_ignore_ascii_case(d))
}

/// Host part of a URL ("https://a.b.com:8080/x" -> "a.b.com").
pub fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit_once('@').map(|(_, h)| h).unwrap_or(authority);
    authority.split(':').next().unwrap_or("")
}

/// Should a request to `req_host`, made by a page on `page_host`, be blocked?
#[cfg_attr(not(windows), allow(dead_code))]
pub fn should_block(req_host: &str, page_host: &str, allow: &[String]) -> bool {
    let Some(d) = domains().find(|d| host_matches(req_host, d)) else { return false };
    !(host_matches(page_host, d) || allow.iter().any(|a| host_matches(page_host, a)))
}

/// Rules in WebKit's content blocker JSON format (macOS and Linux).
#[cfg_attr(windows, allow(dead_code))]
pub fn content_rules(allow: &[String]) -> String {
    let mut rules: Vec<serde_json::Value> = domains()
        .map(|d| {
            serde_json::json!({
                "trigger": {
                    "url-filter": format!("^[^:]+://([^/:]+\\.)?{}[/:]", d.replace('.', "\\.")),
                    "load-type": ["third-party"],
                },
                "action": { "type": "block" },
            })
        })
        .collect();
    if !allow.is_empty() {
        rules.push(serde_json::json!({
            "trigger": {
                "url-filter": ".*",
                "if-domain": allow.iter().map(|a| format!("*{a}")).collect::<Vec<_>>(),
            },
            "action": { "type": "ignore-previous-rules" },
        }));
    }
    serde_json::Value::Array(rules).to_string()
}

#[cfg(not(target_os = "android"))]
pub use native::Blocker;

#[cfg(not(target_os = "android"))]
mod native {
    use std::{cell::RefCell, rc::Rc};
    use wry::WebView;

    /// Handle to the current blocking rules; cheap to clone.
    #[derive(Clone)]
    pub struct Blocker {
        inner: Rc<Inner>,
    }

    struct Inner {
        enabled: RefCell<bool>,
        allow: RefCell<Vec<String>>,
        #[cfg(target_os = "macos")]
        list: RefCell<Option<objc2::rc::Retained<objc2_web_kit::WKContentRuleList>>>,
        #[cfg(target_os = "linux")]
        filter: RefCell<Option<linux::Filter>>,
        #[cfg(target_os = "windows")]
        shared: std::sync::Arc<std::sync::RwLock<(bool, Vec<String>)>>,
    }

    impl Blocker {
        pub fn new() -> Self {
            Self {
                inner: Rc::new(Inner {
                    enabled: RefCell::new(false),
                    allow: RefCell::new(Vec::new()),
                    #[cfg(target_os = "macos")]
                    list: RefCell::new(None),
                    #[cfg(target_os = "linux")]
                    filter: RefCell::new(None),
                    #[cfg(target_os = "windows")]
                    shared: Default::default(),
                }),
            }
        }

        /// Sets the rules. `ready` runs once they are in force, so every open
        /// webview can be updated with [`Blocker::apply`].
        pub fn update(&self, enabled: bool, allow: Vec<String>, ready: impl Fn() + 'static) {
            *self.inner.enabled.borrow_mut() = enabled;
            *self.inner.allow.borrow_mut() = allow.clone();
            #[cfg(target_os = "windows")]
            {
                *self.inner.shared.write().unwrap() = (enabled, allow);
                ready();
            }
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            {
                if !enabled {
                    ready();
                    return;
                }
                let json = super::content_rules(&allow);
                let this = self.clone();
                #[cfg(target_os = "macos")]
                mac::compile(&json, move |list| {
                    *this.inner.list.borrow_mut() = list;
                    ready();
                });
                #[cfg(target_os = "linux")]
                linux::compile(&json, move |filter| {
                    *this.inner.filter.borrow_mut() = filter;
                    ready();
                });
            }
        }

        /// Call once for each new webview.
        pub fn attach(&self, view: &WebView) {
            #[cfg(target_os = "windows")]
            windows::attach(view, self.inner.shared.clone());
            #[cfg(not(target_os = "windows"))]
            self.apply(view);
        }

        /// Puts the current rules into an existing webview.
        pub fn apply(&self, view: &WebView) {
            let enabled = *self.inner.enabled.borrow();
            #[cfg(target_os = "macos")]
            mac::apply(view, enabled.then(|| self.inner.list.borrow().clone()).flatten().as_deref());
            #[cfg(target_os = "linux")]
            linux::apply(view, enabled.then(|| self.inner.filter.borrow().clone()).flatten().as_ref());
            #[cfg(target_os = "windows")]
            let _ = (view, enabled); // the request handler reads the shared state
        }

        /// Reloads a page after the rules changed. On Windows the filter is a
        /// request handler, which never sees scripts the page's memory cache
        /// already holds, so the reload has to skip the cache.
        pub fn reload(view: &WebView) {
            #[cfg(target_os = "windows")]
            windows::reload(view);
            #[cfg(not(target_os = "windows"))]
            let _ = view.reload();
        }
    }

    #[cfg(target_os = "macos")]
    mod mac {
        use block2::RcBlock;
        use objc2::{rc::Retained, MainThreadMarker};
        use objc2_foundation::{NSError, NSString};
        use objc2_web_kit::{WKContentRuleList, WKContentRuleListStore};
        use wry::{WebView, WebViewExtMacOS};

        pub fn compile(json: &str, done: impl Fn(Option<Retained<WKContentRuleList>>) + 'static) {
            let Some(mtm) = MainThreadMarker::new() else { return };
            unsafe {
                let Some(store) = WKContentRuleListStore::defaultStore(mtm) else { return };
                let id = NSString::from_str("rushrome-adblock");
                let source = NSString::from_str(json);
                let block = RcBlock::new(move |list: *mut WKContentRuleList, err: *mut NSError| {
                    if !err.is_null() {
                        eprintln!("rushrome: ad blocker rules failed: {}", (*err).localizedDescription());
                    }
                    done(Retained::retain(list));
                });
                store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(
                    Some(&id),
                    Some(&source),
                    Some(&block),
                );
            }
        }

        pub fn apply(view: &WebView, list: Option<&WKContentRuleList>) {
            unsafe {
                let controller = view.webview().configuration().userContentController();
                controller.removeAllContentRuleLists();
                if let Some(list) = list {
                    controller.addContentRuleList(list);
                }
            }
        }
    }

    #[cfg(target_os = "linux")]
    mod linux {
        use std::{ffi::CString, ptr};
        use webkit2gtk::{ffi, gio, glib, glib::translate::ToGlibPtr, WebViewExt};
        use wry::{WebView, WebViewExtUnix};

        /// A compiled WebKitGTK content filter (reference counted by WebKit).
        pub struct Filter(*mut ffi::WebKitUserContentFilter);
        impl Clone for Filter {
            fn clone(&self) -> Self {
                Filter(unsafe { ffi::webkit_user_content_filter_ref(self.0) })
            }
        }
        impl Drop for Filter {
            fn drop(&mut self) {
                unsafe { ffi::webkit_user_content_filter_unref(self.0) }
            }
        }

        type Done = Box<dyn FnOnce(Option<Filter>)>;

        pub fn compile(json: &str, done: impl FnOnce(Option<Filter>) + 'static) {
            let dir = dirs::data_dir().unwrap_or_default().join("rushrome").join("adblock");
            let _ = std::fs::create_dir_all(&dir);
            let Ok(path) = CString::new(dir.to_string_lossy().as_bytes()) else { return };
            unsafe {
                let store = ffi::webkit_user_content_filter_store_new(path.as_ptr());
                let bytes = glib::ffi::g_bytes_new(json.as_ptr().cast(), json.len());
                let data: *mut Done = Box::into_raw(Box::new(Box::new(done)));
                ffi::webkit_user_content_filter_store_save(
                    store,
                    c"rushrome-adblock".as_ptr(),
                    bytes,
                    ptr::null_mut(),
                    Some(saved),
                    data.cast(),
                );
                glib::ffi::g_bytes_unref(bytes);
            }
        }

        unsafe extern "C" fn saved(
            source: *mut glib::gobject_ffi::GObject,
            result: *mut gio::ffi::GAsyncResult,
            data: glib::ffi::gpointer,
        ) {
            unsafe {
                let mut err: *mut glib::ffi::GError = ptr::null_mut();
                let filter = ffi::webkit_user_content_filter_store_save_finish(source.cast(), result, &mut err);
                if !err.is_null() {
                    eprintln!("rushrome: ad blocker rules failed");
                    glib::ffi::g_error_free(err);
                }
                let done = Box::from_raw(data as *mut Done);
                done((!filter.is_null()).then_some(Filter(filter)));
                glib::gobject_ffi::g_object_unref(source);
            }
        }

        pub fn apply(view: &WebView, filter: Option<&Filter>) {
            let Some(manager) = view.webview().user_content_manager() else { return };
            let manager: *mut ffi::WebKitUserContentManager = manager.to_glib_none().0;
            unsafe {
                ffi::webkit_user_content_manager_remove_all_filters(manager);
                if let Some(f) = filter {
                    ffi::webkit_user_content_manager_add_filter(manager, f.0);
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    mod windows {
        use std::sync::{Arc, RwLock};
        use webview2_com::{
            take_pwstr, Microsoft::Web::WebView2::Win32::*, WebResourceRequestedEventHandler,
        };
        use windows::core::{w, Interface, PWSTR};
        use wry::{WebView, WebViewExtWindows};

        pub fn attach(view: &WebView, state: Arc<RwLock<(bool, Vec<String>)>>) {
            unsafe {
                let webview = view.webview();
                let Ok(env) = webview.cast::<ICoreWebView2_2>().and_then(|w| w.Environment()) else {
                    return;
                };
                if webview
                    .AddWebResourceRequestedFilter(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)
                    .is_err()
                {
                    return;
                }
                let handler = WebResourceRequestedEventHandler::create(Box::new(
                    move |sender: Option<ICoreWebView2>, args: Option<ICoreWebView2WebResourceRequestedEventArgs>| {
                        let (Some(sender), Some(args)) = (sender, args) else { return Ok(()) };
                        let (enabled, allow) = state.read().unwrap().clone();
                        if !enabled {
                            return Ok(());
                        }
                        // Never block a page the user is navigating to.
                        let mut context = COREWEBVIEW2_WEB_RESOURCE_CONTEXT::default();
                        args.ResourceContext(&mut context)?;
                        if context == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT {
                            return Ok(());
                        }
                        let mut uri = PWSTR::null();
                        args.Request()?.Uri(&mut uri)?;
                        let uri = take_pwstr(uri);
                        let mut page = PWSTR::null();
                        sender.Source(&mut page)?;
                        let page = take_pwstr(page);
                        if super::super::should_block(super::super::host_of(&uri), super::super::host_of(&page), &allow) {
                            let response = env.CreateWebResourceResponse(None, 403, w!("Blocked"), w!(""))?;
                            args.SetResponse(&response)?;
                        }
                        Ok(())
                    },
                ));
                let mut token = Default::default();
                let _ = webview.add_WebResourceRequested(&handler, &mut token);
            }
        }

        pub fn reload(view: &WebView) {
            unsafe {
                let webview = view.webview();
                let done = webview.CallDevToolsProtocolMethod(
                    w!("Page.reload"),
                    w!("{\"ignoreCache\":true}"),
                    None::<&ICoreWebView2CallDevToolsProtocolMethodCompletedHandler>,
                );
                if done.is_err() {
                    let _ = webview.Reload();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matching() {
        assert!(host_matches("stats.doubleclick.net", "doubleclick.net"));
        assert!(host_matches("doubleclick.net", "doubleclick.net"));
        assert!(!host_matches("notdoubleclick.net", "doubleclick.net"));
        assert_eq!(host_of("https://user@a.b.com:8080/x?y"), "a.b.com");
    }

    #[test]
    fn third_party_only_and_allow_list() {
        assert!(should_block("ad.doubleclick.net", "news.example.com", &[]));
        assert!(!should_block("www.doubleclick.net", "doubleclick.net", &[]));
        assert!(!should_block("ad.doubleclick.net", "news.example.com", &["example.com".into()]));
        assert!(!should_block("cdn.example.org", "news.example.com", &[]));
    }

    #[test]
    fn rules_are_valid_json() {
        let v: serde_json::Value = serde_json::from_str(&content_rules(&["a.com".into()])).unwrap();
        assert_eq!(v.as_array().unwrap().len(), domains().count() + 1);
    }
}
