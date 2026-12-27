//! Persistent settings for cjoxdu. Loaded from `settings.toml`, written back on change.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Plain Gecko binary (Mozilla Firefox) used for the shell window and headless engine. Empty auto-detects Firefox.
    pub engine_path: PathBuf,
    /// Profile directory handed to the headless Gecko engine.
    pub profile_dir: PathBuf,
    /// Port for the Gecko remote agent used by the headless engine and `cjoxdu serve`.
    pub remote_debugging_port: u16,
    /// `{}` is replaced with the encoded query.
    pub search_template: String,
    pub home_url: String,
    pub theme_mode: String, // dark | light | system
    pub theme_accent: String,
    pub compact_mode: bool,
    pub font_size: u16,
    pub vertical_tabs: bool,
    pub workspaces_enabled: bool,
    pub show_tab_previews: bool,
    pub restore_session_on_start: bool,
    pub confirm_before_quit: bool,
    /// Escape hatch: let shell shortcuts capture combos the page also uses.
    pub override_page_shortcuts: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            engine_path: PathBuf::new(),
            profile_dir: dirs_profile(),
            remote_debugging_port: 9222,
            search_template: "https://search.brave.com/search?q={}".to_string(),
            home_url: "https://example.com".to_string(),
            theme_mode: "dark".to_string(),
            theme_accent: "#e6a35a".to_string(),
            compact_mode: false,
            font_size: 15,
            vertical_tabs: true,
            workspaces_enabled: true,
            show_tab_previews: true,
            restore_session_on_start: true,
            confirm_before_quit: false,
            override_page_shortcuts: false,
        }
    }
}

fn dirs_profile() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("cjoxdu")
        .join("gecko-profile")
}

impl Settings {
    pub fn load(path: &Path) -> Self {
        match fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).unwrap_or_default(),
            Err(_) => Settings::default(),
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(
            path,
            toml::to_string_pretty(self).expect("settings serialize"),
        )
    }

    /// Dotted-key access for the CLI: `vertical_tabs`, `engine_path`, ...
    pub fn get(&self, key: &str) -> Option<String> {
        let v = match key {
            "engine_path" => self.engine_path.display().to_string(),
            "profile_dir" => self.profile_dir.display().to_string(),
            "remote_debugging_port" => self.remote_debugging_port.to_string(),
            "search_template" => self.search_template.clone(),
            "home_url" => self.home_url.clone(),
            "theme_mode" => self.theme_mode.clone(),
            "theme_accent" => self.theme_accent.clone(),
            "compact_mode" => self.compact_mode.to_string(),
            "font_size" => self.font_size.to_string(),
            "vertical_tabs" => self.vertical_tabs.to_string(),
            "workspaces_enabled" => self.workspaces_enabled.to_string(),
            "show_tab_previews" => self.show_tab_previews.to_string(),
            "restore_session_on_start" => self.restore_session_on_start.to_string(),
            "confirm_before_quit" => self.confirm_before_quit.to_string(),
            "override_page_shortcuts" => self.override_page_shortcuts.to_string(),
            _ => return None,
        };
        Some(v)
    }

    /// Returns `Err` on unknown key or unparsable value.
    pub fn set(&mut self, key: &str, value: &str) -> Result<(), String> {
        match key {
            "engine_path" => self.engine_path = PathBuf::from(value),
            "profile_dir" => self.profile_dir = PathBuf::from(value),
            "remote_debugging_port" => {
                let port: u16 = value
                    .parse()
                    .map_err(|_| format!("'{value}' is not a port number"))?;
                if port == 0 {
                    return Err("remote_debugging_port must be 1-65535".to_string());
                }
                self.remote_debugging_port = port;
            }
            "search_template" => {
                if !value.contains("{}") {
                    return Err("search_template must contain {}".to_string());
                }
                self.search_template = value.to_string();
            }
            "home_url" => {
                if value.trim().is_empty() {
                    return Err("home_url cannot be empty".to_string());
                }
                self.home_url = value.to_string();
            }
            "theme_mode" => match value {
                "dark" | "light" | "system" => self.theme_mode = value.to_string(),
                _ => return Err("theme_mode must be dark, light, or system".to_string()),
            },
            "theme_accent" => {
                if value.trim().is_empty() {
                    return Err("theme_accent cannot be empty".to_string());
                }
                if !is_valid_accent(value) {
                    return Err(format!("'{value}' is not a valid color"));
                }
                self.theme_accent = value.to_string();
            }
            "compact_mode" => self.compact_mode = parse_bool(value)?,
            "font_size" => {
                let n: u16 = value
                    .parse()
                    .map_err(|_| format!("'{value}' is not a number"))?;
                if !(10..=28).contains(&n) {
                    return Err("font_size must be 10-28".to_string());
                }
                self.font_size = n;
            }
            "vertical_tabs" => self.vertical_tabs = parse_bool(value)?,
            "workspaces_enabled" => self.workspaces_enabled = parse_bool(value)?,
            "show_tab_previews" => self.show_tab_previews = parse_bool(value)?,
            "restore_session_on_start" => self.restore_session_on_start = parse_bool(value)?,
            "confirm_before_quit" => self.confirm_before_quit = parse_bool(value)?,
            "override_page_shortcuts" => self.override_page_shortcuts = parse_bool(value)?,
            _ => return Err(format!("unknown setting '{key}'")),
        }
        Ok(())
    }
}

fn parse_bool(value: &str) -> Result<bool, String> {
    match value {
        "true" | "1" | "on" => Ok(true),
        "false" | "0" | "off" => Ok(false),
        _ => Err(format!("'{value}' is not true/false")),
    }
}

/// Accept named/system accents (`AccentColor`, `red`) and hex (`#rgb`, `#rrggbb`).
/// Reject empty and malformed hex so the shell's accent field never paints an
/// invalid color.
fn is_valid_accent(value: &str) -> bool {
    let v = value.trim();
    if v.is_empty() {
        return false;
    }
    if !v.starts_with('#') {
        return true;
    }
    let hex = &v[1..];
    (hex.len() == 3 || hex.len() == 6)
        && hex
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f' | b'A'..=b'F'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_roundtrip_through_toml() {
        let dir = std::env::temp_dir().join(format!("crust-test-{}", std::process::id()));
        let path = dir.join("settings.toml");
        let mut s = Settings::default();
        s.set("vertical_tabs", "false").unwrap();
        s.save(&path).unwrap();
        let loaded = Settings::load(&path);
        assert_eq!(loaded, s);
        assert!(!loaded.vertical_tabs);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn rejects_unknown_key_and_bad_value() {
        let mut s = Settings::default();
        assert!(s.set("nope", "1").is_err());
        assert!(s.set("remote_debugging_port", "abc").is_err());
        assert!(s.set("search_template", "no-placeholder").is_err());
        assert!(s.set("theme_mode", "neon").is_err());
        assert!(s.set("font_size", "99").is_err());
    }

    #[test]
    fn override_page_shortcuts_roundtrip() {
        let mut s = Settings::default();
        assert!(!s.override_page_shortcuts);
        s.set("override_page_shortcuts", "true").unwrap();
        assert!(s.override_page_shortcuts);
        assert_eq!(s.get("override_page_shortcuts").as_deref(), Some("true"));
        assert!(s.set("override_page_shortcuts", "maybe").is_err());
    }

    #[test]
    fn new_settings_roundtrip() {
        let mut s = Settings::default();
        s.set("theme_mode", "light").unwrap();
        s.set("home_url", "https://search.brave.com").unwrap();
        s.set("compact_mode", "true").unwrap();
        s.set("font_size", "18").unwrap();
        assert_eq!(s.get("theme_mode").as_deref(), Some("light"));
        assert_eq!(s.get("font_size").as_deref(), Some("18"));
    }

    #[test]
    fn theme_accent_rejects_invalid_color() {
        let mut s = Settings::default();
        assert!(s.set("theme_accent", "#e6a35a").is_ok());
        assert!(s.set("theme_accent", "#fff").is_ok());
        assert!(s.set("theme_accent", "AccentColor").is_ok());
        assert!(s.set("theme_accent", "red").is_ok());
        assert!(s.set("theme_accent", "#zzz").is_err());
        assert!(s.set("theme_accent", "#gggggg").is_err());
        assert!(s.set("theme_accent", "#12").is_err());
        assert_eq!(s.theme_accent, "red");
    }
}
