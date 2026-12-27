//! Browser features: tabs, workspaces, session restore, urlbar classification.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tab {
    pub id: u64,
    pub title: String,
    pub url: String,
    pub workspace: String,
    pub pinned: bool,
    /// Engine target id this tab mirrors; `None` for local-only tabs.
    #[serde(default)]
    pub engine_id: Option<String>,
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BrowserState {
    pub tabs: Vec<Tab>,
    pub active_tab: Option<u64>,
    pub history: Vec<String>,
    next_id: u64,
}

impl BrowserState {
    pub fn open_tab(&mut self, url: &str, workspace: &str) -> u64 {
        self.next_id += 1;
        let id = self.next_id;
        self.tabs.push(Tab {
            id,
            title: title_from_url(url),
            url: url.to_string(),
            workspace: workspace.to_string(),
            pinned: false,
            engine_id: None,
        });
        self.active_tab = Some(id);
        id
    }

    pub fn tab(&self, id: u64) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id == id)
    }

    /// Remember which engine target a local tab mirrors, so close/switch can
    /// address the engine with its own id instead of the numeric local one.
    pub fn set_engine_id(&mut self, id: u64, engine_id: &str) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
            tab.engine_id = Some(engine_id.to_string());
        }
    }

    fn id_for_engine_id(&self, engine_id: &str) -> Option<u64> {
        self.tabs
            .iter()
            .find(|t| t.engine_id.as_deref() == Some(engine_id))
            .map(|t| t.id)
    }

    /// Close the local tab that mirrors `engine_id`, if any.
    pub fn close_by_engine_id(&mut self, engine_id: &str) -> bool {
        match self.id_for_engine_id(engine_id) {
            Some(id) => self.close_tab(id),
            None => false,
        }
    }

    /// Activate the local tab that mirrors `engine_id`, if any.
    pub fn switch_by_engine_id(&mut self, engine_id: &str) -> bool {
        match self.id_for_engine_id(engine_id) {
            Some(id) => self.switch_tab(id),
            None => false,
        }
    }

    pub fn close_tab(&mut self, id: u64) -> bool {
        let before = self.tabs.len();
        self.tabs.retain(|t| t.id != id);
        if self.tabs.len() == before {
            return false;
        }
        if self.active_tab == Some(id) {
            self.active_tab = self.tabs.last().map(|t| t.id);
        }
        true
    }

    pub fn switch_tab(&mut self, id: u64) -> bool {
        if self.tabs.iter().any(|t| t.id == id) {
            self.active_tab = Some(id);
            true
        } else {
            false
        }
    }

    /// Tabs of one workspace, in tab order.
    #[cfg(test)]
    pub fn workspace_tabs(&self, workspace: &str) -> Vec<&Tab> {
        self.tabs
            .iter()
            .filter(|t| t.workspace == workspace)
            .collect()
    }

    pub fn record_visit(&mut self, url: &str) {
        self.history.push(url.to_string());
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(
            path,
            serde_json::to_vec_pretty(self).expect("state serializes"),
        )
    }

    pub fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }
}

fn title_from_url(url: &str) -> String {
    url.trim_start_matches("https://")
        .trim_start_matches("http://")
        .split('/')
        .next()
        .unwrap_or(url)
        .to_string()
}

/// What the urlbar should do with the input.
#[derive(Debug, PartialEq)]
pub enum UrlbarTarget {
    Url(String),
    Search(String),
}

/// Classify urlbar input: looks like a host -> navigate, otherwise search.
pub fn classify(input: &str) -> UrlbarTarget {
    let trimmed = input.trim();
    if trimmed.contains(' ') || trimmed.is_empty() {
        return UrlbarTarget::Search(encode_query(trimmed));
    }
    let looks_like_url = trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("file://")
        || (trimmed.contains('.') && !trimmed.ends_with('.'))
        || trimmed.starts_with("localhost");
    if looks_like_url {
        let url = if trimmed.contains("://") {
            trimmed.to_string()
        } else {
            format!("https://{trimmed}")
        };
        UrlbarTarget::Url(url)
    } else {
        UrlbarTarget::Search(encode_query(trimmed))
    }
}

pub fn search_url(encoded_query: &str, template: &str) -> String {
    template.replace("{}", encoded_query)
}

/// Resolve CLI/urlbar text to a URL or a search URL; empty input is None.
pub fn resolve_input(raw: &str, settings: &crate::settings::Settings) -> Option<String> {
    if raw.trim().is_empty() {
        return None;
    }
    Some(match classify(raw) {
        UrlbarTarget::Url(url) => url,
        UrlbarTarget::Search(query) => search_url(&query, &settings.search_template),
    })
}

fn encode_query(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push('+'),
            _ => {
                out.push('%');
                out.push(hex_upper(b >> 4));
                out.push(hex_upper(b & 0x0f));
            }
        }
    }
    out
}

fn hex_upper(nibble: u8) -> char {
    match nibble {
        0..=9 => (b'0' + nibble) as char,
        10..=15 => (b'A' + (nibble - 10)) as char,
        _ => '0',
    }
}

/// Workspaces are named groups; presence is derived from tabs plus this list
/// so empty workspaces survive a session restore.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Workspaces {
    pub names: Vec<String>,
}

impl Workspaces {
    pub fn ensure(&mut self, name: &str) {
        if !self.names.iter().any(|n| n == name) {
            self.names.push(name.to_string());
        }
    }

    pub fn tabs_by_workspace(&self, state: &BrowserState) -> BTreeMap<String, Vec<u64>> {
        let mut map: BTreeMap<String, Vec<u64>> = BTreeMap::new();
        for name in &self.names {
            map.insert(name.clone(), Vec::new());
        }
        for tab in &state.tabs {
            map.entry(tab.workspace.clone()).or_default().push(tab.id);
        }
        map
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_lifecycle() {
        let mut s = BrowserState::default();
        let a = s.open_tab("https://zen-browser.app", "work");
        let b = s.open_tab("https://example.com", "work");
        assert_ne!(a, b);
        assert_eq!(s.active_tab, Some(b));
        assert!(s.switch_tab(a));
        assert_eq!(s.active_tab, Some(a));
        assert!(s.close_tab(b));
        assert!(!s.close_tab(999));
        assert_eq!(s.workspace_tabs("work").len(), 1);
    }

    #[test]
    fn engine_ids_map_to_local_tabs() {
        let mut s = BrowserState::default();
        let a = s.open_tab("https://example.com", "work");
        s.set_engine_id(a, "9a2c7f31-0000-4000-8000-000000000001");
        assert_eq!(
            s.tab(a).and_then(|t| t.engine_id.as_deref()),
            Some("9a2c7f31-0000-4000-8000-000000000001")
        );
        assert!(s.switch_by_engine_id("9a2c7f31-0000-4000-8000-000000000001"));
        assert_eq!(s.active_tab, Some(a));
        assert!(s.close_by_engine_id("9a2c7f31-0000-4000-8000-000000000001"));
        assert!(s.tabs.is_empty());
        assert!(!s.close_by_engine_id("unknown"));
    }

    #[test]
    fn urlbar_classification() {
        assert_eq!(
            classify("zen-browser.app/x"),
            UrlbarTarget::Url("https://zen-browser.app/x".into())
        );
        assert_eq!(
            classify("https://example.com"),
            UrlbarTarget::Url("https://example.com".into())
        );
        assert_eq!(
            classify("rust borrow checker"),
            UrlbarTarget::Search("rust+borrow+checker".into())
        );
        assert_eq!(
            classify("localhost:8080"),
            UrlbarTarget::Url("https://localhost:8080".into())
        );
    }

    #[test]
    fn session_roundtrip() {
        let dir = std::env::temp_dir().join(format!("cross-session-{}", std::process::id()));
        let path = dir.join("state.json");
        let mut s = BrowserState::default();
        s.open_tab("https://example.com", "work");
        s.record_visit("https://example.com");
        s.save(&path).unwrap();
        let loaded = BrowserState::load(&path);
        assert_eq!(loaded, s);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn empty_workspace_survives() {
        let mut w = Workspaces::default();
        w.ensure("personal");
        let s = BrowserState::default();
        let map = w.tabs_by_workspace(&s);
        assert!(map.contains_key("personal"));
        assert!(map["personal"].is_empty());
    }
}
