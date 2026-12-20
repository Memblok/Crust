//! Engine backends. crust itself is the shell: rendering, networking and sandboxing
//! stay inside the engine process.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

/// A tab/target exposed by the engine's Remote Debugging Protocol.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RdpTarget {
    pub id: String,
    pub title: String,
    pub url: String,
    pub r#type: String,
}

/// Client for the engine's Remote Debugging Protocol (Chrome DevTools Protocol,
/// which Firefox/Zen also speak). Runs over plain HTTP — no async runtime needed.
pub struct RdpClient {
    base: String,
}

impl RdpClient {
    pub fn new(port: u16) -> Self {
        Self { base: format!("http://127.0.0.1:{port}") }
    }

    /// List all open tabs/targets.
    pub fn list_targets(&self) -> Result<Vec<RdpTarget>, String> {
        let body: String = ureq::get(&format!("{}/json/list", self.base))
            .timeout(Duration::from_secs(5))
            .call()
            .map_err(|e| format!("cannot list targets: {e}"))?
            .into_string()
            .map_err(|e| format!("cannot read target list: {e}"))?;

        let resp: serde_json::Value = serde_json::from_str(&body)
            .map_err(|e| format!("cannot parse target list: {e}"))?;

        let arr = resp.as_array().ok_or_else(|| "target list is not an array".to_string())?;
        arr.iter()
            .map(|v| {
                Ok(RdpTarget {
                    id: v["id"]
                        .as_str()
                        .ok_or_else(|| "target missing id".to_string())?
                        .to_string(),
                    title: v["title"]
                        .as_str()
                        .unwrap_or("")
                        .to_string(),
                    url: v["url"]
                        .as_str()
                        .unwrap_or("")
                        .to_string(),
                    r#type: v["type"]
                        .as_str()
                        .unwrap_or("")
                        .to_string(),
                })
            })
            .collect()
    }

    /// Activate (switch to) a tab.
    pub fn activate_target(&self, target_id: &str) -> Result<(), String> {
        ureq::get(&format!("{}/json/activate/{target_id}", self.base))
            .timeout(Duration::from_secs(5))
            .call()
            .map_err(|e| format!("cannot activate target {target_id}: {e}"))?;
        Ok(())
    }

    /// Close a tab.
    pub fn close_target(&self, target_id: &str) -> Result<(), String> {
        ureq::get(&format!("{}/json/close/{target_id}", self.base))
            .timeout(Duration::from_secs(5))
            .call()
            .map_err(|e| format!("cannot close target {target_id}: {e}"))?;
        Ok(())
    }

    /// Open a new tab with `url`.
    pub fn new_target(&self, url: &str) -> Result<RdpTarget, String> {
        let body: String = ureq::get(&format!("{}/json/new?{}", self.base, encode_query_component(url)))
            .timeout(Duration::from_secs(5))
            .call()
            .map_err(|e| format!("cannot open new tab: {e}"))?
            .into_string()
            .map_err(|e| format!("cannot read new-tab response: {e}"))?;

        let resp: serde_json::Value = serde_json::from_str(&body)
            .map_err(|e| format!("cannot parse new-tab response: {e}"))?;

        Ok(RdpTarget {
            id: resp["id"]
                .as_str()
                .ok_or_else(|| "new target missing id".to_string())?
                .to_string(),
            title: resp["title"].as_str().unwrap_or("").to_string(),
            url: resp["url"].as_str().unwrap_or(url).to_string(),
            r#type: resp["type"].as_str().unwrap_or("page").to_string(),
        })
    }
}

fn encode_query_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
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

pub trait Engine {
    fn name(&self) -> &str;
    /// Start the engine showing `url`. Returns the child pid-equivalent handle.
    fn launch(&self, url: &str, profile_dir: &std::path::Path) -> std::io::Result<u32>;
}

/// Drives an installed Gecko build (Firefox, Zen, ...) as the rendering engine.
///
/// Now speaks the Remote Debugging Protocol: after `launch`, call `rdp()` to
/// list, activate, close, or open tabs inside the running engine.
pub struct GeckoEngine {
    pub binary: PathBuf,
    pub remote_debugging_port: u16,
}

impl Engine for GeckoEngine {
    fn name(&self) -> &str {
        "gecko"
    }

    fn launch(&self, url: &str, profile_dir: &std::path::Path) -> std::io::Result<u32> {
        std::fs::create_dir_all(profile_dir)?;
        let child = Command::new(&self.binary)
            .args(["-profile", &profile_dir.display().to_string()])
            .args(["--remote-debugging-port", &self.remote_debugging_port.to_string()])
            .arg(url)
            .stdin(Stdio::null())
            .spawn()?;
        Ok(child.id())
    }
}

impl GeckoEngine {
    /// Return an RDP client bound to this engine's debugging port.
    pub fn rdp(&self) -> RdpClient {
        RdpClient::new(self.remote_debugging_port)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gecko_engine_reports_name() {
        let e = GeckoEngine {
            binary: PathBuf::from("C:\\nope\\missing.exe"),
            remote_debugging_port: 9222,
        };
        assert_eq!(e.name(), "gecko");
    }

    #[test]
    fn new_target_query_encodes_full_url() {
        let url = "https://example.com/page?x=1&y=2#frag";
        assert_eq!(
            encode_query_component(url),
            "https%3A%2F%2Fexample.com%2Fpage%3Fx%3D1%26y%3D2%23frag"
        );
    }
}
