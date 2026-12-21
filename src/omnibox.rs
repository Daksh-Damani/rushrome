//! Address bar logic shared by desktop and Android: turning typed text into a
//! URL, and ranking suggestions from history and bookmarks.
//!
//! Suggestions are computed locally only; nothing typed is sent anywhere until
//! the user presses Enter.

use crate::{pages, store::Store};
use serde::Serialize;
use std::collections::HashMap;

const MAX_SUGGESTIONS: usize = 6;

#[derive(Serialize, Clone)]
pub struct Suggestion {
    /// "search", "url", "history" or "bookmark".
    pub kind: &'static str,
    pub title: String,
    pub detail: String,
    pub url: String,
}

#[derive(Serialize, Default)]
pub struct Suggestions {
    pub items: Vec<Suggestion>,
    /// Text the address bar may auto-complete to (e.g. "github.com" for "git").
    pub inline: Option<String>,
}

/// The host part of `t` is a full IPv4 address as typed ("10.0.2.2:8765/x"),
/// or a bracketed IPv6 one. ("100" is a search, not 0.0.0.100.)
fn is_ip(t: &str) -> bool {
    if t.starts_with('[') {
        return t[1..].split(']').next().is_some_and(|h| h.parse::<std::net::Ipv6Addr>().is_ok());
    }
    let host = t.split(['/', ':', '?', '#']).next().unwrap_or("");
    host.parse::<std::net::Ipv4Addr>().is_ok()
}

/// Returns true when `t` looks like a host name or IP (no scheme, no spaces).
fn looks_like_host(t: &str) -> bool {
    let lower = t.to_ascii_lowercase();
    if lower.starts_with("localhost") || lower.starts_with("127.0.0.1") {
        return true;
    }
    if is_ip(t) {
        return true;
    }
    let Ok(u) = url::Url::parse(&format!("https://{t}")) else { return false };
    let Some(host) = u.host_str() else { return false };
    let tld = host.rsplit('.').next().unwrap_or("");
    host.contains('.') && tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic())
}

/// Turns address bar text into a URL: a URL as typed, a bare host, or a search.
pub fn resolve(store: &Store, input: &str) -> String {
    let t = input.trim();
    if t.is_empty() {
        return pages::internal_url("newtab");
    }
    if let Some(rest) = t.strip_prefix(&format!("{}://", pages::SCHEME)) {
        let page: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        return pages::internal_url(&page);
    }
    let lower = t.to_ascii_lowercase();
    if ["http://", "https://", "file://", "about:", "data:", "view-source:"]
        .iter()
        .any(|s| lower.starts_with(s))
    {
        return t.to_string();
    }
    if !t.contains(char::is_whitespace) && looks_like_host(t) {
        // Local servers and bare IP addresses rarely have certificates.
        let plain = lower.starts_with("localhost") || is_ip(t);
        return format!("{}://{t}", if plain { "http" } else { "https" });
    }
    store.search_url(t)
}

/// "https://www.github.com/rust" -> "github.com/rust"
fn bare(url: &str) -> &str {
    let u = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    u.strip_prefix("www.").unwrap_or(u)
}

fn host_of(url: &str) -> &str {
    bare(url).split(['/', '?', '#']).next().unwrap_or("")
}

pub fn suggest(store: &Store, input: &str) -> Suggestions {
    let q = input.trim();
    if q.is_empty() {
        return Suggestions::default();
    }
    let ql = q.to_lowercase();
    let terms: Vec<&str> = ql.split_whitespace().collect();
    let now = crate::store::now();

    // url -> (title, score, bookmarked)
    let mut cands: HashMap<&str, (&str, i64, bool)> = HashMap::new();
    let mut visits: HashMap<&str, (i64, u64)> = HashMap::new();
    for h in &store.history {
        let v = visits.entry(&h.url).or_insert((0, 0));
        v.0 += 1;
        v.1 = v.1.max(h.visited_at);
    }
    let titles = store
        .history
        .iter()
        .map(|h| (h.url.as_str(), h.title.as_str()))
        .chain(store.bookmarks.iter().map(|b| (b.url.as_str(), b.title.as_str())));
    for (url, title) in titles {
        let b = bare(url).to_lowercase();
        let t = title.to_lowercase();
        let base = if b.starts_with(&ql) {
            100
        } else if terms.iter().all(|w| b.contains(w) || t.contains(w)) {
            40
        } else {
            continue;
        };
        let e = cands.entry(url).or_insert((title, 0, false));
        if e.0.is_empty() {
            e.0 = title;
        }
        e.1 = e.1.max(base);
    }
    for b in &store.bookmarks {
        if let Some(e) = cands.get_mut(b.url.as_str()) {
            e.2 = true;
        }
    }

    let mut ranked: Vec<(&str, &str, i64, bool)> = cands
        .into_iter()
        .map(|(url, (title, base, bm))| {
            let (count, last) = visits.get(url).copied().unwrap_or((0, 0));
            let recent = if now.saturating_sub(last) < 86_400 { 10 } else { 0 };
            (url, title, base + count.min(20) * 3 + if bm { 30 } else { 0 } + recent, bm)
        })
        .collect();
    ranked.sort_by(|a, b| b.2.cmp(&a.2).then(a.0.len().cmp(&b.0.len())));

    // Inline completion: complete to the host of the best prefix match.
    let mut inline = None;
    if !q.contains(char::is_whitespace) && !q.contains('/') {
        if let Some(top) = ranked.iter().find(|r| host_of(r.0).to_lowercase().starts_with(&ql)) {
            let host = host_of(top.0);
            if host.len() > q.len() {
                inline = Some(format!("{}{}", q, &host[q.len()..]));
            }
        }
    }

    let mut items = Vec::new();
    let first_url = resolve(store, inline.as_deref().unwrap_or(q));
    if first_url == store.search_url(q) {
        items.push(Suggestion {
            kind: "search",
            title: q.to_string(),
            detail: format!("{} Search", store.engine().name),
            url: first_url,
        });
    } else {
        items.push(Suggestion {
            kind: "url",
            title: inline.clone().unwrap_or_else(|| q.to_string()),
            detail: first_url.clone(),
            url: first_url,
        });
    }
    for (url, title, _, bm) in ranked {
        if items.len() >= MAX_SUGGESTIONS {
            break;
        }
        if items.iter().any(|s| s.url == url || bare(&s.url).trim_end_matches('/') == bare(url).trim_end_matches('/')) {
            continue;
        }
        items.push(Suggestion {
            kind: if bm { "bookmark" } else { "history" },
            title: if title.is_empty() { bare(url).to_string() } else { title.to_string() },
            detail: bare(url).trim_end_matches('/').to_string(),
            url: url.to_string(),
        });
    }
    // Offer a search as well when the first entry is a URL.
    if items[0].kind == "url" && !items.iter().any(|s| s.kind == "search") {
        items.push(Suggestion {
            kind: "search",
            title: q.to_string(),
            detail: format!("{} Search", store.engine().name),
            url: store.search_url(q),
        });
    }
    Suggestions { items, inline }
}

#[cfg(test)]
mod tests {
    use super::{is_ip, looks_like_host};

    #[test]
    fn hosts_and_searches() {
        assert!(!looks_like_host("100"));
        assert!(!looks_like_host("1.5"));
        assert!(looks_like_host("10.0.2.2:8765"));
        assert!(looks_like_host("192.168.1.1/admin"));
        assert!(looks_like_host("[::1]:8080"));
        assert!(looks_like_host("github.com"));
        assert!(looks_like_host("localhost:3000"));
        assert!(!looks_like_host("rust"));
        assert!(is_ip("10.0.2.2:8765") && !is_ip("github.com"));
    }
}
