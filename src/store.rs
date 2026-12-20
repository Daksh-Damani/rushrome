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
#[serde(default)]
pub struct Settings {
    /// Key into [`ENGINES`].
    pub search_engine: String,
    /// "light", "dark" or "system".
    pub theme: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            search_engine: "google".into(),
            theme: "system".into(),
        }
    }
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
        let dir = dirs::data_dir().map(|d| d.join("rushrome"));
        if let Some(d) = &dir {
            let _ = fs::create_dir_all(d);
        }
        let read = |name: &str| dir.as_ref().and_then(|d| fs::read_to_string(d.join(name)).ok());
        fn parse<T: DeserializeOwned + Default>(s: Option<String>) -> T {
            s.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
        }
        Self {
            history: parse(read("history.json")),
            bookmarks: parse(read("bookmarks.json")),
            settings: parse(read("settings.json")),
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

    pub fn remove_bookmark(&mut self, url: &str) {
        self.bookmarks.retain(|b| b.url != url);
        self.save_bookmarks();
    }
}
