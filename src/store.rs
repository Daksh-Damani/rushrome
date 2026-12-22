//! Persistent browser data: history, bookmarks and settings, stored as JSON
//! files in the platform data directory (e.g. ~/Library/Application Support/rushrome).

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_HISTORY: usize = 5000;

#[derive(Serialize, Deserialize, Clone)]
pub struct HistoryEntry {
    pub url: String,
    pub title: String,
    pub visited_at: u64,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Bookmark {
    pub url: String,
    pub title: String,
    pub added_at: u64,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Download {
    pub id: u64,
    pub url: String,
    pub path: String,
    /// "active", "done" or "failed".
    pub state: String,
    pub started_at: u64,
    /// Started in a private window: shown until the app quits, never saved.
    #[serde(skip)]
    pub private: bool,
}

impl Download {
    pub fn file_name(&self) -> String {
        std::path::Path::new(&self.path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.url.clone())
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Settings {
    /// Key into [`ENGINES`].
    pub search_engine: String,
    /// "light", "dark" or "system".
    pub theme: String,
    /// What opens at start-up: "newtab", "continue" (restore last tabs) or "home".
    pub startup: String,
    /// Home page URL; empty means the new tab page.
    pub homepage: String,
    /// Download folder; empty means the system Downloads folder.
    pub download_dir: String,
    /// Ask where to save each download.
    pub ask_download: bool,
    /// Block ads and trackers.
    pub adblock: bool,
    /// Sites (hosts) where ads and trackers are allowed.
    pub adblock_allow: Vec<String>,
    /// Memory saver: background tabs unused for this many minutes are put to
    /// sleep (unloaded until opened again). 0 turns it off.
    pub sleep_tabs: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            search_engine: "google".into(),
            theme: "system".into(),
            startup: "continue".into(),
            homepage: String::new(),
            download_dir: String::new(),
            ask_download: false,
            adblock: true,
            adblock_allow: Vec::new(),
            sleep_tabs: 30,
        }
    }
}

/// Open tabs of one window, saved so they can be restored at start-up.
#[derive(Serialize, Deserialize, Clone, Default, PartialEq)]
pub struct SessionWindow {
    /// (title, url) per tab.
    pub tabs: Vec<(String, String)>,
    pub active: usize,
    /// Indices of pinned tabs (always the first ones).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pinned: Vec<usize>,
}

pub struct Engine {
    pub key: &'static str,
    pub name: &'static str,
    pub url: &'static str,
}

pub const ENGINES: &[Engine] = &[
    Engine { key: "google", name: "Google", url: "https://www.google.com/search?q={q}" },
    Engine { key: "duckduckgo", name: "DuckDuckGo", url: "https://duckduckgo.com/?q={q}" },
    Engine { key: "bing", name: "Bing", url: "https://www.bing.com/search?q={q}" },
    Engine { key: "brave", name: "Brave Search", url: "https://search.brave.com/search?q={q}" },
    Engine { key: "ecosia", name: "Ecosia", url: "https://www.ecosia.org/search?q={q}" },
];

pub struct Store {
    pub history: Vec<HistoryEntry>,
    pub bookmarks: Vec<Bookmark>,
    pub settings: Settings,
    pub downloads: Vec<Download>,
    /// Windows and tabs from the last run (see [`Settings::startup`]).
    pub last_session: Vec<SessionWindow>,
    /// Android only (not persisted): open tabs as (title, url), and the active index.
    pub session_tabs: Vec<(String, String)>,
    pub session_active: usize,
    dir: Option<PathBuf>,
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl Store {
    pub fn load() -> Self {
        // Android has no XDG-style data dir; use the app's private storage.
        // RUSHROME_DATA_DIR keeps a separate profile (testing, portable installs).
        let custom = std::env::var_os("RUSHROME_DATA_DIR").filter(|d| !d.is_empty()).map(PathBuf::from);
        let dir = if custom.is_some() {
            custom
        } else if cfg!(target_os = "android") {
            Some(PathBuf::from("/data/data/com.rushrome.browser/files"))
        } else {
            dirs::data_dir().map(|d| d.join("rushrome"))
        };
        if let Some(d) = &dir {
            let _ = fs::create_dir_all(d);
        }
        let read = |name: &str| dir.as_ref().and_then(|d| fs::read_to_string(d.join(name)).ok());
        fn parse<T: DeserializeOwned + Default>(s: Option<String>) -> T {
            s.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
        }
        let mut downloads: Vec<Download> = parse(read("downloads.json"));
        // Anything still "active" was interrupted when the app last quit.
        for d in downloads.iter_mut().filter(|d| d.state == "active") {
            d.state = "failed".into();
        }
        Self {
            history: parse(read("history.json")),
            bookmarks: parse(read("bookmarks.json")),
            settings: parse(read("settings.json")),
            downloads,
            last_session: parse(read("session.json")),
            session_tabs: Vec::new(),
            session_active: 0,
            dir,
        }
    }

    fn write<T: Serialize>(&self, name: &str, value: &T) {
        if let Some(d) = &self.dir {
            if let Ok(bytes) = serde_json::to_vec_pretty(value) {
                if let Err(e) = fs::write(d.join(name), bytes) {
                    eprintln!("rushrome: failed to save {name}: {e}");
                }
            }
        }
    }

    pub fn save_history(&self) {
        self.write("history.json", &self.history);
    }
    pub fn save_bookmarks(&self) {
        self.write("bookmarks.json", &self.bookmarks);
    }
    pub fn save_settings(&self) {
        self.write("settings.json", &self.settings);
    }
    pub fn save_session(&mut self, windows: Vec<SessionWindow>) {
        if windows != self.last_session {
            self.last_session = windows;
            self.write("session.json", &self.last_session);
        }
    }

    /// Removes history and finished downloads from the last `secs` seconds
    /// (everything when `secs` is 0).
    pub fn clear_since(&mut self, secs: u64, history: bool, downloads: bool) {
        let cutoff = if secs == 0 { 0 } else { now().saturating_sub(secs) };
        if history {
            self.history.retain(|h| h.visited_at < cutoff);
            self.save_history();
        }
        if downloads {
            self.downloads.retain(|d| d.state == "active" || d.started_at < cutoff);
            self.save_downloads();
        }
    }

    /// The page the home button and "home" start-up option open.
    pub fn home_url(&self) -> String {
        if self.settings.homepage.trim().is_empty() {
            crate::pages::internal_url("newtab")
        } else {
            crate::omnibox::resolve(self, &self.settings.homepage)
        }
    }

    pub fn save_downloads(&self) {
        let keep: Vec<&Download> = self.downloads.iter().filter(|d| !d.private).collect();
        self.write("downloads.json", &keep);
    }

    #[cfg(not(target_os = "android"))] // Android downloads go through DownloadManager
    pub fn start_download(&mut self, url: &str, path: &str, private: bool) -> u64 {
        let id = self.downloads.iter().map(|d| d.id).max().unwrap_or(0) + 1;
        self.downloads.push(Download {
            id,
            url: url.to_string(),
            path: path.to_string(),
            state: "active".into(),
            started_at: now(),
            private,
        });
        self.save_downloads();
        id
    }

    #[cfg(not(target_os = "android"))] // Android downloads go through DownloadManager
    /// Marks the most recent active download of `url` finished; returns its file name.
    pub fn finish_download(&mut self, url: &str, path: Option<String>, ok: bool) -> Option<String> {
        let d = self
            .downloads
            .iter_mut()
            .rev()
            .find(|d| d.url == url && d.state == "active")?;
        d.state = if ok { "done" } else { "failed" }.into();
        if let Some(p) = path.filter(|p| !p.is_empty()) {
            d.path = p;
        }
        let name = d.file_name();
        self.save_downloads();
        Some(name)
    }

    #[cfg(not(target_os = "android"))] // Android downloads go through DownloadManager
    pub fn active_downloads(&self) -> usize {
        self.downloads.iter().filter(|d| d.state == "active").count()
    }

    pub fn clear_downloads(&mut self) {
        self.downloads.retain(|d| d.state == "active");
        self.save_downloads();
    }

    pub fn engine(&self) -> &'static Engine {
        ENGINES
            .iter()
            .find(|e| e.key == self.settings.search_engine)
            .unwrap_or(&ENGINES[0])
    }

    pub fn search_url(&self, query: &str) -> String {
        let q: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
        self.engine().url.replace("{q}", &q)
    }

    pub fn add_visit(&mut self, url: &str, title: &str) {
        match self.history.last_mut() {
            // Reloads / repeated loads of the same page just bump the timestamp.
            Some(last) if last.url == url => {
                last.visited_at = now();
                if !title.is_empty() {
                    last.title = title.to_string();
                }
            }
            _ => self.history.push(HistoryEntry {
                url: url.to_string(),
                title: title.to_string(),
                visited_at: now(),
            }),
        }
        if self.history.len() > MAX_HISTORY {
            let extra = self.history.len() - MAX_HISTORY;
            self.history.drain(..extra);
        }
        self.save_history();
    }

    pub fn update_title(&mut self, url: &str, title: &str) {
        if title.is_empty() {
            return;
        }
        if let Some(e) = self.history.iter_mut().rev().take(20).find(|e| e.url == url) {
            if e.title != title {
                e.title = title.to_string();
                self.save_history();
            }
        }
    }

    pub fn delete_history(&mut self, url: &str, visited_at: u64) {
        self.history
            .retain(|e| !(e.url == url && e.visited_at == visited_at));
        self.save_history();
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
        self.save_history();
    }

    pub fn is_bookmarked(&self, url: &str) -> bool {
        self.bookmarks.iter().any(|b| b.url == url)
    }

    /// Returns whether the page is bookmarked after toggling.
    pub fn toggle_bookmark(&mut self, url: &str, title: &str) -> bool {
        let added = if self.is_bookmarked(url) {
            self.bookmarks.retain(|b| b.url != url);
            false
        } else {
            self.bookmarks.push(Bookmark {
                url: url.to_string(),
                title: if title.is_empty() { url.to_string() } else { title.to_string() },
                added_at: now(),
            });
            true
        };
        self.save_bookmarks();
        added
    }

    /// Adds bookmarks that aren't there yet; returns how many were added.
    #[cfg_attr(target_os = "android", allow(dead_code))] // desktop only
    pub fn import_bookmarks(&mut self, items: Vec<(String, String)>) -> usize {
        let mut added = 0;
        for (title, url) in items {
            if url.is_empty() || self.is_bookmarked(&url) {
                continue;
            }
            self.bookmarks.push(Bookmark {
                title: if title.is_empty() { url.clone() } else { title },
                url,
                added_at: now(),
            });
            added += 1;
        }
        if added > 0 {
            self.save_bookmarks();
        }
        added
    }

    pub fn remove_bookmark(&mut self, url: &str) {
        self.bookmarks.retain(|b| b.url != url);
        self.save_bookmarks();
    }
}
