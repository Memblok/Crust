//! Local JSON stores for Cross browser features: history, bookmarks, downloads
//! and per-tab flags (pin/mute). Files live beside `state.json` under the Cross
//! data directory and are safe to rebuild if missing.

use serde::{Deserialize, Serialize};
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
}
