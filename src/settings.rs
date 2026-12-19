//! Persistent settings for crust. Loaded from `settings.toml`, written back on change.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Absolute path to the Gecko engine binary (zen.exe, firefox.exe, ...).
    pub engine_path: PathBuf,
    /// Profile directory handed to the engine via `-profile`.
    pub profile_dir: PathBuf,
    /// Port for the engine Remote Debugging Protocol listener.
    pub remote_debugging_port: u16,
    /// `{}` is replaced with the encoded query.
    pub search_template: String,
    pub vertical_tabs: bool,
    pub workspaces_enabled: bool,
    /// Escape hatch: let shell shortcuts capture combos the page also uses.
    pub override_page_shortcuts: bool,
    pub theme_accent: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            engine_path: PathBuf::from(r"C:\Program Files\Zen Browser\zen.exe"),
            profile_dir: dirs_profile(),
            remote_debugging_port: 9222,
            search_template: "https://duckduckgo.com/?q={}".to_string(),
            vertical_tabs: true,
            workspaces_enabled: true,
            override_page_shortcuts: false,
            theme_accent: "AccentColor".to_string(),
        }
    }
}

fn dirs_profile() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("crust")
        .join("profile")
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
        fs::write(path, toml::to_string_pretty(self).expect("settings serialize"))
    }

    /// Dotted-key access for the CLI: `vertical_tabs`, `engine_path`, ...
    pub fn get(&self, key: &str) -> Option<String> {
        let v = match key {
            "engine_path" => self.engine_path.display().to_string(),
            "profile_dir" => self.profile_dir.display().to_string(),
            "remote_debugging_port" => self.remote_debugging_port.to_string(),
            "search_template" => self.search_template.clone(),
            "vertical_tabs" => self.vertical_tabs.to_string(),
            "workspaces_enabled" => self.workspaces_enabled.to_string(),
            "override_page_shortcuts" => self.override_page_shortcuts.to_string(),
            "theme_accent" => self.theme_accent.clone(),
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
                self.remote_debugging_port = value
                    .parse()
                    .map_err(|_| format!("'{value}' is not a port number"))?
            }
            "search_template" => {
                if !value.contains("{}") {
                    return Err("search_template must contain {}".to_string());
                }
                self.search_template = value.to_string();
            }
            "vertical_tabs" => self.vertical_tabs = parse_bool(value)?,
            "workspaces_enabled" => self.workspaces_enabled = parse_bool(value)?,
            "override_page_shortcuts" => self.override_page_shortcuts = parse_bool(value)?,
            "theme_accent" => self.theme_accent = value.to_string(),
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
}
