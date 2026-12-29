//! Local JSON stores for Cross browser features: history, bookmarks, downloads,
//! per-tab flags (pin/mute), session snapshots, suspended workspaces and
//! permission rules. Files live beside `state.json` under the Cross data
//! directory and are safe to rebuild if missing.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn load_json<T: Default + for<'de> Deserialize<'de>>(path: &Path) -> T {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn save_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(
        path,
        serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
}

/// Display title fallback from a URL host (`https://example.com/a` -> `example.com`).
pub fn host_title(url: &str) -> String {
    url.trim_start_matches("https://")
        .trim_start_matches("http://")
        .split('/')
        .next()
        .unwrap_or(url)
        .to_string()
}

// ---- History -------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: u64,
    pub url: String,
    pub title: String,
    pub visited_at: u64,
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct History {
    #[serde(default)]
    pub entries: Vec<HistoryEntry>,
    #[serde(default)]
    next_id: u64,
}

impl History {
    pub fn load(path: &Path) -> Self {
        load_json(path)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        save_json(path, self)
    }

    pub fn add(&mut self, url: &str, title: &str) -> Option<HistoryEntry> {
        let url = url.trim();
        if url.is_empty() {
            return None;
        }
        self.next_id += 1;
        let title = if title.trim().is_empty() {
            host_title(url)
        } else {
            title.trim().to_string()
        };
        let entry = HistoryEntry {
            id: self.next_id,
            url: url.to_string(),
            title,
            visited_at: now(),
        };
        self.entries.push(entry.clone());
        Some(entry)
    }

    /// Newest-first entries, optionally filtered by a case-insensitive substring
    /// of URL or title, capped at `limit`.
    pub fn recent(&self, query: &str, limit: usize) -> Vec<HistoryEntry> {
        let q = query.trim().to_lowercase();
        let mut out: Vec<HistoryEntry> = self
            .entries
            .iter()
            .filter(|e| {
                q.is_empty()
                    || e.url.to_lowercase().contains(&q)
                    || e.title.to_lowercase().contains(&q)
            })
            .cloned()
            .collect();
        out.sort_by(|a, b| b.visited_at.cmp(&a.visited_at).then(b.id.cmp(&a.id)));
        out.truncate(limit);
        out
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.id != id);
        self.entries.len() != before
    }

    pub fn clear(&mut self) -> usize {
        let n = self.entries.len();
        self.entries.clear();
        n
    }
}

// ---- Bookmarks -----------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bookmark {
    pub id: u64,
    pub url: String,
    pub title: String,
    pub folder: String,
    pub created_at: u64,
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Bookmarks {
    #[serde(default)]
    pub items: Vec<Bookmark>,
    #[serde(default)]
    next_id: u64,
}

impl Bookmarks {
    pub fn load(path: &Path) -> Self {
        load_json(path)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        save_json(path, self)
    }

    pub fn add(&mut self, url: &str, title: &str, folder: &str) -> Option<Bookmark> {
        let url = url.trim();
        if url.is_empty() {
            return None;
        }
        self.next_id += 1;
        let title = if title.trim().is_empty() {
            host_title(url)
        } else {
            title.trim().to_string()
        };
        let folder = if folder.trim().is_empty() {
            "Bookmarks".to_string()
        } else {
            folder.trim().to_string()
        };
        let mark = Bookmark {
            id: self.next_id,
            url: url.to_string(),
            title,
            folder,
            created_at: now(),
        };
        self.items.push(mark.clone());
        Some(mark)
    }

    pub fn update(
        &mut self,
        id: u64,
        url: Option<&str>,
        title: Option<&str>,
        folder: Option<&str>,
    ) -> Option<Bookmark> {
        let mark = self.items.iter_mut().find(|b| b.id == id)?;
        if let Some(url) = url {
            if !url.trim().is_empty() {
                mark.url = url.trim().to_string();
            }
        }
        if let Some(title) = title {
            mark.title = title.trim().to_string();
        }
        if let Some(folder) = folder {
            if !folder.trim().is_empty() {
                mark.folder = folder.trim().to_string();
            }
        }
        Some(mark.clone())
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.items.len();
        self.items.retain(|b| b.id != id);
        self.items.len() != before
    }

    /// Newest-first.
    pub fn list(&self) -> Vec<Bookmark> {
        let mut out = self.items.clone();
        out.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(b.id.cmp(&a.id)));
        out
    }
}

// ---- Downloads -----------------------------------------------------------

pub const DOWNLOAD_STATUSES: [&str; 5] =
    ["in_progress", "paused", "completed", "cancelled", "failed"];

pub fn is_download_status(status: &str) -> bool {
    DOWNLOAD_STATUSES.contains(&status)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Download {
    pub id: u64,
    pub url: String,
    pub filename: String,
    pub path: String,
    pub status: String,
    pub received_bytes: u64,
    pub total_bytes: u64,
    pub created_at: u64,
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Downloads {
    #[serde(default)]
    pub items: Vec<Download>,
    #[serde(default)]
    next_id: u64,
}

/// Best-effort filename from a URL path; falls back to `download`.
pub fn filename_from_url(url: &str) -> String {
    let no_fragment = url.split('#').next().unwrap_or(url);
    let no_query = no_fragment.split('?').next().unwrap_or(no_fragment);
    let rest = no_query
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(no_query);
    let last = rest.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    if last.is_empty() || last.contains(':') || !rest.trim_end_matches('/').contains('/') {
        "download".to_string()
    } else {
        last.to_string()
    }
}

impl Downloads {
    pub fn load(path: &Path) -> Self {
        load_json(path)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        save_json(path, self)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add(
        &mut self,
        url: &str,
        filename: &str,
        path: &str,
        status: &str,
        received_bytes: u64,
        total_bytes: u64,
    ) -> Result<Download, String> {
        let url = url.trim();
        if url.is_empty() {
            return Err("missing url".to_string());
        }
        let status = if status.trim().is_empty() {
            "in_progress"
        } else {
            status.trim()
        };
        if !is_download_status(status) {
            return Err(format!("unknown download status '{status}'"));
        }
        let filename = if filename.trim().is_empty() {
            filename_from_url(url)
        } else {
            filename.trim().to_string()
        };
        let path = if path.trim().is_empty() {
            format!("Downloads\\{filename}")
        } else {
            path.trim().to_string()
        };
        self.next_id += 1;
        let item = Download {
            id: self.next_id,
            url: url.to_string(),
            filename,
            path,
            status: status.to_string(),
            received_bytes,
            total_bytes,
            created_at: now(),
        };
        self.items.push(item.clone());
        Ok(item)
    }

    pub fn update_status(&mut self, id: u64, status: &str) -> Result<Download, String> {
        if !is_download_status(status) {
            return Err(format!("unknown download status '{status}'"));
        }
        let item = self
            .items
            .iter_mut()
            .find(|d| d.id == id)
            .ok_or_else(|| format!("no download {id}"))?;
        item.status = status.to_string();
        Ok(item.clone())
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.items.len();
        self.items.retain(|d| d.id != id);
        self.items.len() != before
    }

    /// Newest-first.
    pub fn list(&self) -> Vec<Download> {
        let mut out = self.items.clone();
        out.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(b.id.cmp(&a.id)));
        out
    }
}

// ---- Tab flags: pin / mute ----------------------------------------------

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TabFlags {
    #[serde(default)]
    pub pinned: Vec<String>,
    #[serde(default)]
    pub muted: Vec<String>,
}

impl TabFlags {
    pub fn load(path: &Path) -> Self {
        load_json(path)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        save_json(path, self)
    }

    pub fn is_pinned(&self, context: &str) -> bool {
        self.pinned.iter().any(|c| c == context)
    }

    pub fn is_muted(&self, context: &str) -> bool {
        self.muted.iter().any(|c| c == context)
    }

    pub fn set_pinned(&mut self, context: &str, pinned: bool) {
        self.pinned.retain(|c| c != context);
        if pinned {
            self.pinned.push(context.to_string());
        }
    }

    pub fn set_muted(&mut self, context: &str, muted: bool) {
        self.muted.retain(|c| c != context);
        if muted {
            self.muted.push(context.to_string());
        }
    }

    /// Drop flags for a closed tab.
    pub fn forget(&mut self, context: &str) {
        self.pinned.retain(|c| c != context);
        self.muted.retain(|c| c != context);
    }
}

// ---- Omnibox suggestions -------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Suggestion {
    pub kind: String,
    pub title: String,
    pub url: String,
}

/// Bookmark and history matches for an omnibox query, ranked without a limit:
/// title/URL prefix matches first, then bookmarks before history, newest first.
/// Dedupes by exact URL with bookmarks winning. Empty query returns no matches.
pub fn match_suggestions(bookmarks: &Bookmarks, history: &History, query: &str) -> Vec<Suggestion> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let mut seen: HashSet<String> = HashSet::new();
    let mut scored: Vec<(u8, u8, u64, Suggestion)> = Vec::new();
    for bookmark in bookmarks.list() {
        if seen.contains(&bookmark.url) {
            continue;
        }
        let title = bookmark.title.to_lowercase();
        let url = bookmark.url.to_lowercase();
        if !title.contains(&q) && !url.contains(&q) {
            continue;
        }
        seen.insert(bookmark.url.clone());
        let prefix = u8::from(!(title.starts_with(&q) || url.starts_with(&q)));
        let display = if bookmark.title.trim().is_empty() {
            host_title(&bookmark.url)
        } else {
            bookmark.title.clone()
        };
        scored.push((
            prefix,
            0,
            bookmark.created_at,
            Suggestion {
                kind: "bookmark".to_string(),
                title: display,
                url: bookmark.url.clone(),
            },
        ));
    }
    for entry in history.recent("", usize::MAX) {
        if seen.contains(&entry.url) {
            continue;
        }
        let title = entry.title.to_lowercase();
        let url = entry.url.to_lowercase();
        if !title.contains(&q) && !url.contains(&q) {
            continue;
        }
        seen.insert(entry.url.clone());
        let prefix = u8::from(!(title.starts_with(&q) || url.starts_with(&q)));
        scored.push((
            prefix,
            1,
            entry.visited_at,
            Suggestion {
                kind: "history".to_string(),
                title: entry.title.clone(),
                url: entry.url.clone(),
            },
        ));
    }
    scored.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(b.2.cmp(&a.2)));
    scored.into_iter().map(|(_, _, _, s)| s).collect()
}

// ---- Session snapshot: restore on start / quit ---------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionTab {
    pub title: String,
    pub url: String,
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionStore {
    #[serde(default)]
    pub tabs: Vec<SessionTab>,
}

impl SessionStore {
    pub fn load(path: &Path) -> Self {
        load_json(path)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        save_json(path, self)
    }

    pub fn clear(path: &Path) -> Result<(), String> {
        Self::default().save(path)
    }
}

// ---- Suspended workspaces ------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SuspendedTab {
    pub title: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SuspendedWorkspace {
    pub workspace: String,
    #[serde(default)]
    pub tabs: Vec<SuspendedTab>,
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Suspended {
    #[serde(default)]
    pub workspaces: Vec<SuspendedWorkspace>,
}

impl Suspended {
    pub fn load(path: &Path) -> Self {
        load_json(path)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        save_json(path, self)
    }

    pub fn list(&self) -> Vec<SuspendedWorkspace> {
        let mut out = self.workspaces.clone();
        out.sort_by(|a, b| a.workspace.cmp(&b.workspace));
        out
    }

    /// Merge closed tabs into a workspace's suspended list, deduping by URL.
    /// Returns the workspace's full suspended list after the merge.
    pub fn merge_suspended(&mut self, workspace: &str, tabs: &[SuspendedTab]) -> Vec<SuspendedTab> {
        let index = match self
            .workspaces
            .iter()
            .position(|w| w.workspace == workspace)
        {
            Some(index) => index,
            None => {
                self.workspaces.push(SuspendedWorkspace {
                    workspace: workspace.to_string(),
                    tabs: Vec::new(),
                });
                self.workspaces.len() - 1
            }
        };
        let entry = &mut self.workspaces[index];
        for tab in tabs {
            if !entry.tabs.iter().any(|t| t.url == tab.url) {
                entry.tabs.push(tab.clone());
            }
        }
        entry.tabs.clone()
    }

    pub fn take(&mut self, workspace: &str) -> Vec<SuspendedTab> {
        match self
            .workspaces
            .iter()
            .position(|w| w.workspace == workspace)
        {
            Some(index) => self.workspaces.remove(index).tabs,
            None => Vec::new(),
        }
    }

    pub fn put_remaining(&mut self, workspace: &str, tabs: &[SuspendedTab]) {
        self.workspaces.retain(|w| w.workspace != workspace);
        if !tabs.is_empty() {
            self.workspaces.push(SuspendedWorkspace {
                workspace: workspace.to_string(),
                tabs: tabs.to_vec(),
            });
        }
    }
}

// ---- Permission decisions ------------------------------------------------

pub const PERMISSION_STATES: [&str; 3] = ["granted", "denied", "prompt"];

pub fn is_permission_state(state: &str) -> bool {
    PERMISSION_STATES.contains(&state)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PermissionRule {
    pub origin: String,
    pub permission: String,
    pub state: String,
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Permissions {
    #[serde(default)]
    pub rules: Vec<PermissionRule>,
}

impl Permissions {
    pub fn load(path: &Path) -> Self {
        load_json(path)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        save_json(path, self)
    }

    pub fn list(&self) -> Vec<PermissionRule> {
        let mut out = self.rules.clone();
        out.sort_by(|a, b| {
            a.origin
                .cmp(&b.origin)
                .then(a.permission.cmp(&b.permission))
        });
        out
    }

    pub fn set(&mut self, origin: &str, permission: &str, state: &str) -> Result<(), String> {
        if !is_permission_state(state) {
            return Err(format!("unknown permission state '{state}'"));
        }
        self.rules
            .retain(|r| !(r.origin == origin && r.permission == permission));
        if state != "prompt" {
            self.rules.push(PermissionRule {
                origin: origin.to_string(),
                permission: permission.to_string(),
                state: state.to_string(),
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("cross-library-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn history_adds_searches_and_persists() {
        let dir = temp("history");
        let path = dir.join("history.json");
        let mut h = History::load(&path);
        let a = h.add("https://example.com/a", "Example A").unwrap();
        let b = h.add("https://rust-lang.org", "").unwrap();
        assert!(b.id > a.id);
        assert_eq!(b.title, "rust-lang.org");
        assert!(h.add("  ", "empty").is_none());
        h.save(&path).unwrap();

        let loaded = History::load(&path);
        assert_eq!(loaded.entries.len(), 2);
        let found = loaded.recent("rust", 10);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].url, "https://rust-lang.org");
        assert_eq!(loaded.recent("", 1).len(), 1);

        let mut h = loaded;
        assert!(h.remove(a.id));
        assert_eq!(h.entries.len(), 1);
        assert_eq!(h.clear(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn bookmarks_crud_persists() {
        let dir = temp("bookmarks");
        let path = dir.join("bookmarks.json");
        let mut b = Bookmarks::load(&path);
        let m = b.add("https://example.com", "Example", "").unwrap();
        assert_eq!(m.folder, "Bookmarks");
        let updated = b
            .update(m.id, None, Some("New title"), Some("Work"))
            .unwrap();
        assert_eq!(updated.title, "New title");
        assert_eq!(updated.folder, "Work");
        b.add("https://rust-lang.org", "Rust", "Work").unwrap();
        b.save(&path).unwrap();

        let loaded = Bookmarks::load(&path);
        assert_eq!(loaded.items.len(), 2);
        assert_eq!(loaded.list()[0].url, "https://rust-lang.org");
        let mut b = loaded;
        assert!(b.remove(m.id));
        assert!(!b.remove(999));
        assert_eq!(b.items.len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn downloads_track_status_and_persist() {
        let dir = temp("downloads");
        let path = dir.join("downloads.json");
        let mut d = Downloads::load(&path);
        assert_eq!(
            filename_from_url("https://x.test/files/a.pdf?token=1#p"),
            "a.pdf"
        );
        assert_eq!(filename_from_url("https://x.test/"), "download");
        let item = d
            .add("https://x.test/files/a.pdf", "", "", "", 10, 100)
            .unwrap();
        assert_eq!(item.filename, "a.pdf");
        assert_eq!(item.status, "in_progress");
        assert!(d.add("https://x.test/b", "b", "b", "bogus", 0, 0).is_err());
        d.update_status(item.id, "paused").unwrap();
        assert!(d.update_status(item.id, "nope").is_err());
        assert!(d.update_status(999, "paused").is_err());
        d.save(&path).unwrap();

        let loaded = Downloads::load(&path);
        assert_eq!(loaded.items.len(), 1);
        assert_eq!(loaded.items[0].status, "paused");
        let mut d = loaded;
        assert!(d.remove(item.id));
        assert!(d.items.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn tab_flags_pin_mute_forget_and_persist() {
        let dir = temp("flags");
        let path = dir.join("tab-flags.json");
        let mut f = TabFlags::load(&path);
        f.set_pinned("ctx-1", true);
        f.set_muted("ctx-1", true);
        f.set_pinned("ctx-2", true);
        assert!(f.is_pinned("ctx-1"));
        assert!(f.is_muted("ctx-1"));
        f.set_pinned("ctx-1", false);
        assert!(!f.is_pinned("ctx-1"));
        assert!(f.is_pinned("ctx-2"));
        f.save(&path).unwrap();

        let mut loaded = TabFlags::load(&path);
        assert_eq!(loaded.pinned, vec!["ctx-2".to_string()]);
        assert_eq!(loaded.muted, vec!["ctx-1".to_string()]);
        loaded.forget("ctx-1");
        assert!(!loaded.is_muted("ctx-1"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn suggestions_rank_prefix_bookmarks_then_newest_history_without_dupes() {
        let mut bookmarks = Bookmarks::default();
        bookmarks.add("https://rust-lang.org", "Rust", "").unwrap();
        bookmarks
            .add("https://example.com/rust-guide", "Guide", "")
            .unwrap();
        let mut history = History::default();
        history.add("https://rust-lang.org", "Rust dup").unwrap();
        history
            .add("https://blog.example/rust", "Learning Rust")
            .unwrap();
        history
            .add("https://news.example/other", "Daily news")
            .unwrap();

        assert!(match_suggestions(&bookmarks, &history, "  ").is_empty());

        let out = match_suggestions(&bookmarks, &history, "RUST");
        assert_eq!(out.len(), 3);
        // Prefix matches on bookmarks come first; bookmark beats history for the same URL.
        assert_eq!(out[0].kind, "bookmark");
        assert_eq!(out[0].url, "https://rust-lang.org");
        assert_eq!(out[1].url, "https://example.com/rust-guide");
        assert_eq!(out[2].kind, "history");
        assert_eq!(out[2].url, "https://blog.example/rust");

        // A bookmark whose title does not match does not hide a matching history entry.
        let mut b2 = Bookmarks::default();
        b2.add("https://example.com", "Example", "").unwrap();
        let mut h2 = History::default();
        h2.add("https://example.com", "Example news").unwrap();
        let out = match_suggestions(&b2, &h2, "news");
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].kind, "history");
    }

    #[test]
    fn session_store_roundtrips_and_clears() {
        let dir = temp("session");
        let path = dir.join("session.json");
        let store = SessionStore {
            tabs: vec![
                SessionTab {
                    title: "One".into(),
                    url: "https://example.com/1".into(),
                },
                SessionTab {
                    title: "Two".into(),
                    url: "https://example.com/2".into(),
                },
            ],
        };
        store.save(&path).unwrap();
        let loaded = SessionStore::load(&path);
        assert_eq!(loaded, store);
        SessionStore::clear(&path).unwrap();
        assert!(SessionStore::load(&path).tabs.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn suspended_merges_dedupes_takes_and_keeps_remaining() {
        let dir = temp("suspended");
        let path = dir.join("suspended.json");
        let mut s = Suspended::default();
        let a = SuspendedTab {
            title: "A".into(),
            url: "https://example.com/a".into(),
        };
        let b = SuspendedTab {
            title: "B".into(),
            url: "https://example.com/b".into(),
        };
        s.merge_suspended("work", std::slice::from_ref(&a));
        let merged = s.merge_suspended("work", &[a.clone(), b.clone()]);
        assert_eq!(merged.len(), 2);
        let merged = s.merge_suspended("home", std::slice::from_ref(&b));
        assert_eq!(merged.len(), 1);
        s.save(&path).unwrap();

        let mut loaded = Suspended::load(&path);
        assert_eq!(loaded.list().len(), 2);
        let taken = loaded.take("work");
        assert_eq!(taken.len(), 2);
        loaded.put_remaining("work", &[a.clone()]);
        assert_eq!(loaded.list().len(), 2);
        loaded.put_remaining("work", &[]);
        assert_eq!(loaded.list().len(), 1);
        assert_eq!(loaded.list()[0].workspace, "home");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn permissions_set_lists_and_prompt_removes_rule() {
        let dir = temp("permissions");
        let path = dir.join("permissions.json");
        let mut p = Permissions::default();
        assert!(p
            .set("https://example.com", "geolocation", "bogus")
            .is_err());
        p.set("https://example.com", "geolocation", "granted")
            .unwrap();
        p.set("https://example.com", "notifications", "denied")
            .unwrap();
        p.set("https://example.com", "geolocation", "denied")
            .unwrap();
        assert_eq!(p.list().len(), 2);
        p.save(&path).unwrap();

        let mut loaded = Permissions::load(&path);
        loaded
            .set("https://example.com", "geolocation", "prompt")
            .unwrap();
        assert_eq!(loaded.list().len(), 1);
        assert_eq!(loaded.list()[0].permission, "notifications");
        let _ = std::fs::remove_dir_all(dir);
    }
}
