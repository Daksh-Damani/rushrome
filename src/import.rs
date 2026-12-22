//! Bookmark import from other browsers on this computer.
//!
//! Chrome, Brave, Edge, Vivaldi, Arc and Chromium all keep bookmarks in the
//! same JSON file (`<profile>/Bookmarks`), so one reader covers them all.

use serde_json::Value;
use std::path::PathBuf;

/// A browser whose bookmarks can be imported.
pub struct Source {
    pub key: &'static str,
    pub name: &'static str,
    pub file: PathBuf,
}

/// (key, name, profile folder relative to the platform's base folder).
#[cfg(target_os = "macos")]
const KNOWN: &[(&str, &str, &str)] = &[
    ("chrome", "Google Chrome", "Google/Chrome"),
    ("brave", "Brave", "BraveSoftware/Brave-Browser"),
    ("edge", "Microsoft Edge", "Microsoft Edge"),
    ("arc", "Arc", "Arc/User Data"),
    ("vivaldi", "Vivaldi", "Vivaldi"),
    ("chromium", "Chromium", "Chromium"),
];
#[cfg(target_os = "windows")]
const KNOWN: &[(&str, &str, &str)] = &[
    ("chrome", "Google Chrome", "Google/Chrome/User Data"),
    ("brave", "Brave", "BraveSoftware/Brave-Browser/User Data"),
    ("edge", "Microsoft Edge", "Microsoft/Edge/User Data"),
    ("vivaldi", "Vivaldi", "Vivaldi/User Data"),
    ("chromium", "Chromium", "Chromium/User Data"),
];
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const KNOWN: &[(&str, &str, &str)] = &[
    ("chrome", "Google Chrome", "google-chrome"),
    ("brave", "Brave", "BraveSoftware/Brave-Browser"),
    ("edge", "Microsoft Edge", "microsoft-edge"),
    ("vivaldi", "Vivaldi", "vivaldi"),
    ("chromium", "Chromium", "chromium"),
];

fn base() -> Option<PathBuf> {
    // macOS: ~/Library/Application Support, Windows: %LOCALAPPDATA%, Linux: ~/.config
    if cfg!(target_os = "windows") { dirs::data_local_dir() } else { dirs::config_dir() }
}

/// Browsers installed here that have a bookmarks file.
pub fn sources() -> Vec<Source> {
    let Some(base) = base() else { return Vec::new() };
    KNOWN
        .iter()
        .map(|(key, name, dir)| Source { key, name, file: base.join(dir).join("Default").join("Bookmarks") })
        .filter(|s| s.file.is_file())
        .collect()
}

/// Reads one browser's bookmarks as (title, url), in its own order.
pub fn read(key: &str) -> Option<Vec<(String, String)>> {
    let src = sources().into_iter().find(|s| s.key == key)?;
    let json: Value = serde_json::from_str(&std::fs::read_to_string(&src.file).ok()?).ok()?;
    Some(parse(&json))
}

/// Walks the bookmark bar, then the other folders, flattening folders.
pub fn parse(json: &Value) -> Vec<(String, String)> {
    fn walk(node: &Value, out: &mut Vec<(String, String)>) {
        if node["type"] == "url" {
            let url = node["url"].as_str().unwrap_or("");
            if url.starts_with("http://") || url.starts_with("https://") {
                out.push((node["name"].as_str().unwrap_or("").to_string(), url.to_string()));
            }
        }
        for child in node["children"].as_array().into_iter().flatten() {
            walk(child, out);
        }
    }
    let mut out = Vec::new();
    for root in ["bookmark_bar", "other", "synced"] {
        walk(&json["roots"][root], &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_chrome_bookmarks() {
        let json = serde_json::json!({ "roots": {
            "bookmark_bar": { "type": "folder", "children": [
                { "type": "url", "name": "Rust", "url": "https://www.rust-lang.org/" },
                { "type": "folder", "name": "Dev", "children": [
                    { "type": "url", "name": "Docs", "url": "https://docs.rs/" },
                    { "type": "url", "name": "Script", "url": "javascript:alert(1)" }
                ]}
            ]},
            "other": { "type": "folder", "children": [
                { "type": "url", "name": "Example", "url": "http://example.com/" }
            ]}
        }});
        let got = super::parse(&json);
        let urls: Vec<_> = got.iter().map(|(_, u)| u.as_str()).collect();
        assert_eq!(urls, ["https://www.rust-lang.org/", "https://docs.rs/", "http://example.com/"]);
        assert_eq!(got[1].0, "Docs");
    }
}
