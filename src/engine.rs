//! Engine backends. cross itself is the shell: rendering, networking and sandboxing
//! stay inside the engine process.

use crate::privacy::write_profile_files;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{connect, Message, WebSocket};

/// A top-level page context exposed by the engine's WebDriver BiDi remote agent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RdpTarget {
    pub id: String,
    pub title: String,
    pub url: String,
    pub r#type: String,
    /// Context id that opened this tab (`originalOpener` in BiDi), when known.
    #[serde(default)]
    pub opener: Option<String>,
}

/// A remote-agent call failure. Protocol errors leave the session usable;
/// transport errors mean the socket must be dropped and reopened.
#[derive(Debug)]
pub enum BiDiError {
    Protocol(String),
    Transport(String),
}

impl std::fmt::Display for BiDiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BiDiError::Protocol(m) | BiDiError::Transport(m) => f.write_str(m),
        }
    }
}

/// Client for the engine's remote agent. Current Gecko (Firefox 141+) removed
/// CDP and speaks WebDriver BiDi on `ws://127.0.0.1:<port>/session`.
pub struct BiDiClient {
    socket: WebSocket<MaybeTlsStream<TcpStream>>,
    next_id: u64,
    /// BiDi events seen while waiting for command replies; drained by EngineLink.
    events: Vec<(String, Value)>,
}

/// Lifecycle events used for real loading state (BiDi has no numeric progress),
/// plus file input picker openings so the shell can supply selected paths.
const SESSION_EVENTS: [&str; 6] = [
    "browsingContext.navigationStarted",
    "browsingContext.load",
    "browsingContext.domContentLoaded",
    "browsingContext.navigationAborted",
    "browsingContext.navigationFailed",
    "input.fileDialogOpened",
];

impl BiDiClient {
    pub fn connect(port: u16) -> Result<Self, String> {
        let url = format!("ws://127.0.0.1:{port}/session");
        let (mut socket, _) = connect(url.as_str())
            .map_err(|e| format!("cannot connect to engine remote agent: {e}"))?;
        if let MaybeTlsStream::Plain(stream) = socket.get_mut() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(8)));
            let _ = stream.set_write_timeout(Some(Duration::from_secs(4)));
        }
        let mut client = Self {
            socket,
            next_id: 0,
            events: Vec::new(),
        };
        let mut attempts = 0;
        loop {
            match client.call("session.new", json!({ "capabilities": {} })) {
                Ok(_) => break,
                Err(BiDiError::Protocol(msg))
                    if msg.contains("Maximum number of active sessions") && attempts < 3 =>
                {
                    // A just-closed socket can take a moment to release its session.
                    attempts += 1;
                    std::thread::sleep(Duration::from_millis(200));
                }
                Err(e) => return Err(format!("cannot start engine session: {e}")),
            }
        }
        // Subscribe to load lifecycle events. Older Gecko builds may reject an
        // individual event name, so fall back to one-by-one subscriptions.
        if client
            .call("session.subscribe", json!({ "events": SESSION_EVENTS }))
            .is_err()
        {
            for event in SESSION_EVENTS {
                let _ = client.call("session.subscribe", json!({ "events": [event] }));
            }
        }
        client.events.clear();
        Ok(client)
    }

    fn take_events(&mut self) -> Vec<(String, Value)> {
        std::mem::take(&mut self.events)
    }

    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, BiDiError> {
        self.next_id += 1;
        let request_id = self.next_id;
        let message = json!({ "id": request_id, "method": method, "params": params });
        self.socket
            .send(Message::Text(message.to_string().into()))
            .map_err(|e| BiDiError::Transport(format!("engine send failed: {e}")))?;
        loop {
            let frame = self
                .socket
                .read()
                .map_err(|e| BiDiError::Transport(format!("engine read failed: {e}")))?;
            match frame {
                Message::Text(text) => {
                    let value: Value = serde_json::from_str(text.as_str())
                        .map_err(|e| BiDiError::Transport(format!("bad engine reply: {e}")))?;
                    match value.get("id").and_then(Value::as_u64) {
                        Some(id) if id == request_id => {
                            if value.get("type").and_then(Value::as_str) == Some("error") {
                                let msg = value
                                    .get("message")
                                    .and_then(Value::as_str)
                                    .unwrap_or("engine error");
                                return Err(BiDiError::Protocol(format!("{method}: {msg}")));
                            }
                            return Ok(value.get("result").cloned().unwrap_or(Value::Null));
                        }
                        Some(_) => continue,
                        None => {
                            if let Some(event) = value.get("method").and_then(Value::as_str) {
                                let params = value.get("params").cloned().unwrap_or(Value::Null);
                                self.events.push((event.to_string(), params));
                            }
                            continue;
                        }
                    }
                }
                Message::Ping(payload) => {
                    self.socket
                        .send(Message::Pong(payload))
                        .map_err(|e| BiDiError::Transport(format!("engine pong failed: {e}")))?;
                }
                Message::Close(_) => {
                    return Err(BiDiError::Transport(
                        "engine closed the connection".to_string(),
                    ))
                }
                _ => {}
            }
        }
    }

    pub fn get_tree(&mut self) -> Result<Vec<RdpTarget>, BiDiError> {
        let result = self.call("browsingContext.getTree", json!({}))?;
        Ok(parse_tree(&result))
    }

    pub fn title(&mut self, context: &str) -> Result<String, BiDiError> {
        let result = self.call(
            "script.evaluate",
            json!({
                "expression": "document.title",
                "target": { "context": context },
                "awaitPromise": false,
            }),
        )?;
        Ok(result
            .pointer("/result/value")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string())
    }

    pub fn list_targets(&mut self) -> Result<Vec<RdpTarget>, BiDiError> {
        let mut targets = self.get_tree()?;
        for target in &mut targets {
            target.title = self.title(&target.id).unwrap_or_default();
        }
        Ok(targets)
    }

    pub fn create_tab(&mut self, url: Option<&str>) -> Result<String, BiDiError> {
        let result = self.call("browsingContext.create", json!({ "type": "tab" }))?;
        let context = result
            .get("context")
            .and_then(Value::as_str)
            .ok_or_else(|| BiDiError::Protocol("engine did not return a context id".to_string()))?
            .to_string();
        if let Some(url) = url {
            if !url.is_empty() {
                self.navigate(&context, url)?;
            }
        }
        Ok(context)
    }

    pub fn navigate(&mut self, context: &str, url: &str) -> Result<String, BiDiError> {
        let result = self.call(
            "browsingContext.navigate",
            json!({ "context": context, "url": url, "wait": "none" }),
        )?;
        Ok(result
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or(url)
            .to_string())
    }

    pub fn reload(&mut self, context: &str) -> Result<(), BiDiError> {
        self.call("browsingContext.reload", json!({ "context": context }))?;
        Ok(())
    }

    pub fn traverse_history(&mut self, context: &str, delta: i32) -> Result<(), BiDiError> {
        self.call(
            "browsingContext.traverseHistory",
            json!({ "context": context, "delta": delta }),
        )?;
        Ok(())
    }

    pub fn close_tab(&mut self, context: &str) -> Result<(), BiDiError> {
        self.call("browsingContext.close", json!({ "context": context }))?;
        Ok(())
    }

    pub fn activate(&mut self, context: &str) -> Result<(), BiDiError> {
        self.call("browsingContext.activate", json!({ "context": context }))?;
        Ok(())
    }

    pub fn set_viewport(
        &mut self,
        context: &str,
        width: u32,
        height: u32,
    ) -> Result<(), BiDiError> {
        self.call(
            "browsingContext.setViewport",
            json!({
                "context": context,
                "viewport": { "width": width, "height": height },
            }),
        )?;
        Ok(())
    }

    pub fn capture_screenshot(&mut self, context: &str) -> Result<String, BiDiError> {
        let result = self.call(
            "browsingContext.captureScreenshot",
            json!({ "context": context }),
        )?;
        result
            .get("data")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| BiDiError::Protocol("engine screenshot had no data".to_string()))
    }

    /// Current page title and URL in one round trip, for live tab sync.
    pub fn page_info(&mut self, context: &str) -> Result<(String, String), BiDiError> {
        let result = self.call(
            "script.evaluate",
            json!({
                "expression": "JSON.stringify({ title: document.title, url: location.href })",
                "target": { "context": context },
                "awaitPromise": false,
            }),
        )?;
        let raw = result
            .pointer("/result/value")
            .and_then(Value::as_str)
            .unwrap_or("");
        let value: Value = serde_json::from_str(raw).unwrap_or(Value::Null);
        Ok((
            value
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            value
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        ))
    }

    pub fn perform_actions(&mut self, context: &str, actions: &Value) -> Result<(), BiDiError> {
        if !actions.is_array() {
            return Err(BiDiError::Protocol("actions must be an array".to_string()));
        }
        self.call(
            "input.performActions",
            json!({ "context": context, "actions": actions }),
        )?;
        Ok(())
    }

    /// Stop the current load; BiDi has no stop command, so stop via page script.
    pub fn stop_loading(&mut self, context: &str) -> Result<(), BiDiError> {
        self.call(
            "script.evaluate",
            json!({
                "expression": "window.stop(); true",
                "target": { "context": context },
                "awaitPromise": false,
            }),
        )?;
        Ok(())
    }

    /// Find text in the page with the browser's own find engine. An empty query
    /// clears the selection.
    pub fn find(
        &mut self,
        context: &str,
        query: &str,
        backwards: bool,
        case_sensitive: bool,
        whole_word: bool,
    ) -> Result<bool, BiDiError> {
        let expression = if query.is_empty() {
            "(window.getSelection() && window.getSelection().removeAllRanges(), false)".to_string()
        } else {
            format!(
                "window.find({}, {}, {}, true, {}, false, false)",
                json!(query),
                case_sensitive,
                backwards,
                whole_word
            )
        };
        let result = self.call(
            "script.evaluate",
            json!({
                "expression": expression,
                "target": { "context": context },
                "awaitPromise": false,
            }),
        )?;
        Ok(result
            .pointer("/result/value")
            .and_then(Value::as_bool)
            .unwrap_or(false))
    }

    /// Supply files to the page's file input described by a pending dialog.
    pub fn set_files(
        &mut self,
        context: &str,
        element: &Value,
        files: &[String],
    ) -> Result<(), BiDiError> {
        self.call(
            "input.setFiles",
            json!({ "context": context, "element": element, "files": files }),
        )?;
        Ok(())
    }

    /// Set a site permission through BiDi (`granted`, `denied`, or `prompt`).
    pub fn set_permission(
        &mut self,
        origin: &str,
        permission: &str,
        state: &str,
    ) -> Result<(), BiDiError> {
        self.call(
            "permissions.setPermission",
            json!({
                "descriptor": { "name": permission },
                "state": state,
                "origin": origin,
            }),
        )?;
        Ok(())
    }

    pub fn close_browser(&mut self) -> Result<(), BiDiError> {
        self.call("browser.close", json!({}))?;
        Ok(())
    }
}

impl Drop for BiDiClient {
    fn drop(&mut self) {
        let _ = self.socket.close(None);
        let _ = self.socket.flush();
    }
}

/// Flatten BiDi's browsing-context tree into top-level tabs. Frames stay inside
/// their parent and are not tabs.
pub fn parse_tree(result: &Value) -> Vec<RdpTarget> {
    let Some(contexts) = result.get("contexts").and_then(Value::as_array) else {
        return Vec::new();
    };
    contexts
        .iter()
        .filter(|c| c.get("parent").map(Value::is_null).unwrap_or(true))
        .filter_map(|c| {
            let id = c.get("context").and_then(Value::as_str)?.to_string();
            let opener = c
                .get("originalOpener")
                .and_then(Value::as_str)
                .map(str::to_string);
            Some(RdpTarget {
                id,
                title: String::new(),
                url: c
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                r#type: "page".to_string(),
                opener,
            })
        })
        .collect()
}

/// A file input picker opened by page content and waiting for selected paths.
#[derive(Debug, Clone)]
pub struct FileDialog {
    pub id: String,
    pub context: String,
    pub multiple: bool,
    /// Serialized BiDi node reference kept server-side for `input.setFiles`.
    element: Value,
}

/// A persistent, reconnecting link to one engine remote agent. The HTTP server
/// shares this across request threads; each command runs under the mutex.
pub struct EngineLink {
    port: u16,
    client: Mutex<Option<BiDiClient>>,
    viewports: Mutex<HashMap<String, (u32, u32)>>,
    /// Last known (time, title, url) per context. Keeps screenshot polls to a
    /// single BiDi round trip instead of adding a script.evaluate every frame.
    info: Mutex<HashMap<String, (Instant, String, String)>>,
    /// True while a context is loading, driven by BiDi load lifecycle events.
    loads: Mutex<HashMap<String, bool>>,
    /// File input pickers reported via `input.fileDialogOpened`.
    file_dialogs: Mutex<Vec<FileDialog>>,
    next_dialog_id: AtomicU64,
}

impl EngineLink {
    pub fn new(port: u16) -> Self {
        Self {
            port,
            client: Mutex::new(None),
            viewports: Mutex::new(HashMap::new()),
            info: Mutex::new(HashMap::new()),
            loads: Mutex::new(HashMap::new()),
            file_dialogs: Mutex::new(Vec::new()),
            next_dialog_id: AtomicU64::new(0),
        }
    }

    fn set_loading(&self, context: &str, loading: bool) {
        if let Ok(mut loads) = self.loads.lock() {
            loads.insert(context.to_string(), loading);
        }
    }

    fn invalidate_info(&self, context: &str) {
        if let Ok(mut info) = self.info.lock() {
            info.remove(context);
        }
    }

    /// True while the context has a navigation in flight.
    pub fn is_loading(&self, context: &str) -> bool {
        self.loads
            .lock()
            .ok()
            .and_then(|m| m.get(context).copied())
            .unwrap_or(false)
    }

    fn apply_events(&self, events: Vec<(String, Value)>) {
        for (method, params) in events {
            let Some(context) = params.get("context").and_then(Value::as_str) else {
                continue;
            };
            match method.as_str() {
                "browsingContext.navigationStarted" => {
                    if let Ok(mut loads) = self.loads.lock() {
                        loads.insert(context.to_string(), true);
                    }
                }
                "browsingContext.load"
                | "browsingContext.navigationAborted"
                | "browsingContext.navigationFailed" => {
                    if let Ok(mut loads) = self.loads.lock() {
                        loads.insert(context.to_string(), false);
                    }
                }
                "input.fileDialogOpened" => {
                    let Some(element) = params.get("element").cloned() else {
                        continue;
                    };
                    let multiple = params
                        .get("multiple")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    if let Ok(mut dialogs) = self.file_dialogs.lock() {
                        let id = self.next_dialog_id.fetch_add(1, Ordering::Relaxed) + 1;
                        dialogs.push(FileDialog {
                            id: format!("fd-{id}"),
                            context: context.to_string(),
                            multiple,
                            element,
                        });
                    }
                }
                _ => {}
            }
        }
    }

    fn with_client<T>(
        &self,
        f: impl FnOnce(&mut BiDiClient) -> Result<T, BiDiError>,
    ) -> Result<T, String> {
        let mut guard = self
            .client
            .lock()
            .map_err(|_| "engine client lock poisoned".to_string())?;
        if guard.is_none() {
            *guard = Some(BiDiClient::connect(self.port)?);
        }
        let client = guard.as_mut().expect("client was just connected");
        let result = f(client);
        let events = client.take_events();
        if let Err(BiDiError::Transport(_)) = &result {
            // Drop a dead socket; the next call reconnects cleanly. Protocol
            // errors (bad params, unknown context) keep the live session.
            *guard = None;
        }
        drop(guard);
        self.apply_events(events);
        result.map_err(|e| e.to_string())
    }

    /// Read-only call: retry once on a fresh session if the cached one went stale.
    pub fn list_targets(&self) -> Result<Vec<RdpTarget>, String> {
        match self.with_client(|c| c.list_targets()) {
            Ok(targets) => Ok(targets),
            Err(_) => self.with_client(|c| c.list_targets()),
        }
    }

    /// Cheap connection/count probe for `/api/status`: no per-tab title lookup.
    pub fn context_count(&self) -> Result<usize, String> {
        match self.with_client(|c| c.get_tree()) {
            Ok(targets) => Ok(targets.len()),
            Err(_) => self
                .with_client(|c| c.get_tree())
                .map(|targets| targets.len()),
        }
    }

    pub fn create_tab(&self, url: Option<&str>) -> Result<String, String> {
        let loading = url.is_some_and(|u| !u.trim().is_empty());
        let result = self.with_client(|c| c.create_tab(url));
        if let Ok(context) = &result {
            if loading {
                let known = self
                    .loads
                    .lock()
                    .ok()
                    .is_some_and(|m| m.contains_key(context));
                if !known {
                    self.set_loading(context, true);
                }
            }
        }
        result
    }

    pub fn navigate(&self, context: &str, url: &str) -> Result<String, String> {
        let previous = self.loads.lock().ok().and_then(|m| m.get(context).copied());
        self.set_loading(context, true);
        match self.with_client(|c| c.navigate(context, url)) {
            Ok(url) => {
                self.invalidate_info(context);
                Ok(url)
            }
            Err(e) => {
                if let Some(previous) = previous {
                    self.set_loading(context, previous);
                }
                Err(e)
            }
        }
    }

    pub fn reload(&self, context: &str) -> Result<(), String> {
        let previous = self.loads.lock().ok().and_then(|m| m.get(context).copied());
        self.set_loading(context, true);
        match self.with_client(|c| c.reload(context)) {
            Ok(()) => {
                self.invalidate_info(context);
                Ok(())
            }
            Err(e) => {
                if let Some(previous) = previous {
                    self.set_loading(context, previous);
                }
                Err(e)
            }
        }
    }

    pub fn traverse_history(&self, context: &str, delta: i32) -> Result<(), String> {
        let previous = self.loads.lock().ok().and_then(|m| m.get(context).copied());
        self.set_loading(context, true);
        match self.with_client(|c| c.traverse_history(context, delta)) {
            Ok(()) => {
                self.invalidate_info(context);
                Ok(())
            }
            Err(e) => {
                if let Some(previous) = previous {
                    self.set_loading(context, previous);
                }
                Err(e)
            }
        }
    }

    pub fn close_tab(&self, context: &str) -> Result<(), String> {
        let result = self.with_client(|c| c.close_tab(context));
        if let Ok(mut viewports) = self.viewports.lock() {
            viewports.remove(context);
        }
        if let Ok(mut info) = self.info.lock() {
            info.remove(context);
        }
        if let Ok(mut loads) = self.loads.lock() {
            loads.remove(context);
        }
        if let Ok(mut dialogs) = self.file_dialogs.lock() {
            dialogs.retain(|d| d.context != context);
        }
        result
    }

    pub fn activate(&self, context: &str) -> Result<(), String> {
        self.with_client(|c| c.activate(context))
    }

    pub fn perform_actions(&self, context: &str, actions: &Value) -> Result<(), String> {
        self.with_client(|c| c.perform_actions(context, actions))
    }

    /// Stop the current load and clear the loading flag.
    pub fn stop_loading(&self, context: &str) -> Result<(), String> {
        let result = self.with_client(|c| c.stop_loading(context));
        if result.is_ok() {
            self.set_loading(context, false);
        }
        result
    }

    /// Browser find on the page; empty query clears the selection.
    pub fn find(
        &self,
        context: &str,
        query: &str,
        backwards: bool,
        case_sensitive: bool,
        whole_word: bool,
    ) -> Result<bool, String> {
        self.with_client(|c| c.find(context, query, backwards, case_sensitive, whole_word))
    }

    /// Open a new tab at the source context's current URL.
    pub fn duplicate_tab(&self, context: &str) -> Result<(String, String), String> {
        let cached = self
            .info
            .lock()
            .ok()
            .and_then(|m| m.get(context).cloned())
            .filter(|(at, _, _)| at.elapsed() < Duration::from_secs(2))
            .map(|(_, _, url)| url);
        let url = match cached {
            Some(url) => url,
            None => self.with_client(|c| c.page_info(context))?.1,
        };
        let new_context = if url.trim().is_empty() {
            self.create_tab(None)?
        } else {
            self.create_tab(Some(&url))?
        };
        Ok((new_context, url))
    }

    /// Pending file input pickers, after draining any events queued on the
    /// engine socket with a cheap read-only round trip.
    pub fn file_dialogs(&self) -> Vec<FileDialog> {
        let _ = self.with_client(|c| c.call("browsingContext.getTree", json!({})).map(|_| ()));
        self.file_dialogs
            .lock()
            .map(|dialogs| dialogs.clone())
            .unwrap_or_default()
    }

    /// Supply selected paths to a pending file input picker.
    pub fn accept_file_dialog(&self, id: &str, files: &[String]) -> Result<FileDialog, String> {
        if files.is_empty() {
            return Err("missing files".to_string());
        }
        if files.iter().any(|f| f.trim().is_empty()) {
            return Err("file paths cannot be empty".to_string());
        }
        let dialog = self
            .file_dialogs
            .lock()
            .map_err(|_| "file dialog lock poisoned".to_string())?
            .iter()
            .find(|d| d.id == id)
            .cloned()
            .ok_or_else(|| format!("no pending file dialog '{id}'"))?;
        self.with_client(|c| c.set_files(&dialog.context, &dialog.element, files))?;
        if let Ok(mut dialogs) = self.file_dialogs.lock() {
            dialogs.retain(|d| d.id != id);
        }
        Ok(dialog)
    }

    /// Drop a pending file dialog locally; BiDi has no native cancel command.
    pub fn dismiss_file_dialog(&self, id: &str) -> Result<FileDialog, String> {
        let mut dialogs = self
            .file_dialogs
            .lock()
            .map_err(|_| "file dialog lock poisoned".to_string())?;
        let index = dialogs
            .iter()
            .position(|d| d.id == id)
            .ok_or_else(|| format!("no pending file dialog '{id}'"))?;
        Ok(dialogs.remove(index))
    }

    /// Apply a site permission decision through BiDi.
    pub fn set_permission(
        &self,
        origin: &str,
        permission: &str,
        state: &str,
    ) -> Result<(), String> {
        self.with_client(|c| c.set_permission(origin, permission, state))
    }

    /// Ask the engine to exit through BiDi; used when the cross shell window closes.
    pub fn close_browser(&self) -> Result<(), String> {
        self.with_client(|c| c.close_browser())
    }

    /// One screenshot plus live page info, reusing the cached viewport size.
    pub fn snapshot(
        &self,
        context: &str,
        width: u32,
        height: u32,
    ) -> Result<(String, String, String), String> {
        let width = width.clamp(160, 4096);
        let height = height.clamp(120, 4096);
        let mut viewports = self
            .viewports
            .lock()
            .map_err(|_| "viewport lock poisoned".to_string())?;
        let needs_resize = viewports.get(context).copied() != Some((width, height));
        let result = self.with_client(|c| {
            if needs_resize {
                c.set_viewport(context, width, height)?;
            }
            let data = c.capture_screenshot(context)?;
            // Page title/URL changes slowly; refresh at most every 2s rather
            // than adding a script.evaluate to every screenshot poll.
            let cached = self.info.lock().ok().and_then(|m| m.get(context).cloned());
            let (title, url) = match cached {
                Some((at, title, url)) if at.elapsed() < Duration::from_secs(2) => (title, url),
                previous => match c.page_info(context) {
                    Ok((title, url)) => (title, url),
                    Err(_) => previous
                        .map(|(_, title, url)| (title, url))
                        .unwrap_or_default(),
                },
            };
            if let Ok(mut info) = self.info.lock() {
                info.insert(
                    context.to_string(),
                    (Instant::now(), title.clone(), url.clone()),
                );
            }
            Ok((data, title, url))
        })?;
        if needs_resize {
            viewports.insert(context.to_string(), (width, height));
        }
        Ok(result)
    }
}

pub trait Engine {
    fn name(&self) -> &str;
    /// Start the engine showing `url`. Returns the child pid-equivalent handle.
    fn launch(&self, url: &str, profile_dir: &std::path::Path) -> std::io::Result<u32>;
}

/// Prefs written on every launch so the dedicated engine profile never restores
/// old tabs or shows startup UI.
const ENGINE_USER_JS: &str = "\
user_pref(\"browser.startup.page\", 0);
user_pref(\"browser.aboutwelcome.enabled\", false);
user_pref(\"browser.shell.checkDefaultBrowser\", false);
user_pref(\"browser.sessionstore.resume_from_crash\", false);
user_pref(\"browser.sessionstore.max_resumed_crashes\", 0);
user_pref(\"browser.tabs.warnOnClose\", false);
user_pref(\"datareporting.policy.dataSubmissionEnabled\", false);
user_pref(\"app.normandy.enabled\", false);
";

/// Drop Firefox session-restore files so a previous run (especially one killed
/// from outside) cannot reopen stale tabs on the next launch.
pub(crate) fn clear_session_restore(profile_dir: &Path) -> std::io::Result<()> {
    for name in ["sessionstore.jsonlz4", "sessionCheckpoints.json"] {
        match std::fs::remove_file(profile_dir.join(name)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    match std::fs::remove_dir_all(profile_dir.join("sessionstore-backups")) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Drives an installed plain Gecko build (Mozilla Firefox) as the rendering engine.
pub struct GeckoEngine {
    pub binary: PathBuf,
    pub remote_debugging_port: u16,
}

impl Engine for GeckoEngine {
    fn name(&self) -> &str {
        "gecko"
    }

    fn launch(&self, url: &str, profile_dir: &std::path::Path) -> std::io::Result<u32> {
        // Firefox may restore a crashed session even with startup.page = 0, so
        // disable crash restore here and let cross supply the initial tab.
        write_profile_files(profile_dir, ENGINE_USER_JS)?;
        clear_session_restore(profile_dir)?;
        let child = Command::new(&self.binary)
            .arg("--headless")
            .arg("--no-first-run")
            .args(["-profile", &profile_dir.display().to_string()])
            .args([
                "--remote-debugging-port",
                &self.remote_debugging_port.to_string(),
            ])
            .arg(url)
            .env("MOZ_REMOTE_SETTINGS_DISABLED", "1")
            .env("MOZ_CRASHREPORTER_DISABLE", "1")
            .stdin(Stdio::null())
            .spawn()?;
        Ok(child.id())
    }
}

impl GeckoEngine {
    /// Return an engine link bound to this engine's remote-agent port.
    pub fn link(&self) -> EngineLink {
        EngineLink::new(self.remote_debugging_port)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::thread;

    #[test]
    fn clear_session_restore_drops_crash_state_but_keeps_profile_data() {
        let dir = std::env::temp_dir().join(format!("cross-engine-test-{}", std::process::id()));
        let backups = dir.join("sessionstore-backups");
        std::fs::create_dir_all(&backups).unwrap();
        std::fs::write(dir.join("sessionstore.jsonlz4"), b"stale").unwrap();
        std::fs::write(dir.join("sessionCheckpoints.json"), b"stale").unwrap();
        std::fs::write(backups.join("recovery.jsonlz4"), b"stale").unwrap();
        std::fs::write(dir.join("cookies.sqlite"), b"keep").unwrap();

        clear_session_restore(&dir).unwrap();

        assert!(!dir.join("sessionstore.jsonlz4").exists());
        assert!(!dir.join("sessionCheckpoints.json").exists());
        assert!(!backups.exists());
        assert!(dir.join("cookies.sqlite").exists());
        // Missing restore files are harmless on a fresh profile.
        clear_session_restore(&dir).unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn gecko_engine_reports_name() {
        let e = GeckoEngine {
            binary: PathBuf::from("C:\\nope\\missing.exe"),
            remote_debugging_port: 9222,
        };
        assert_eq!(e.name(), "gecko");
    }

    #[test]
    fn parse_tree_keeps_top_level_tabs_and_opener() {
        let result = json!({
            "contexts": [
                {
                    "context": "ctx-1",
                    "url": "https://example.com",
                    "originalOpener": null,
                    "parent": null,
                    "children": [
                        { "context": "frame-1", "url": "https://ads.example", "parent": "ctx-1", "children": [] }
                    ]
                },
                {
                    "context": "ctx-2",
                    "url": "https://opened.example",
                    "originalOpener": "ctx-1",
                    "parent": null,
                    "children": []
                }
            ]
        });
        let tabs = parse_tree(&result);
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs[0].id, "ctx-1");
        assert_eq!(tabs[0].opener, None);
        assert_eq!(tabs[1].opener.as_deref(), Some("ctx-1"));
    }

    #[test]
    fn bidi_client_talks_to_mock_remote_agent() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = Arc::clone(&stop);
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut ws = tungstenite::accept(stream).unwrap();
            loop {
                let frame = match ws.read() {
                    Ok(f) => f,
                    Err(_) => break,
                };
                let Message::Text(text) = frame else { break };
                let req: Value = serde_json::from_str(text.as_str()).unwrap();
                let id = req["id"].as_u64().unwrap();
                let method = req["method"].as_str().unwrap();
                let result = match method {
                    "session.new" => json!({ "sessionId": "test" }),
                    "browsingContext.getTree" => json!({
                        "contexts": [
                            { "context": "ctx-1", "url": "https://example.com", "originalOpener": null, "parent": null, "children": [] }
                        ]
                    }),
                    "script.evaluate" => {
                        let expr = req["params"]["expression"].as_str().unwrap_or("");
                        let value = if expr.contains("JSON.stringify") {
                            "{\"title\":\"Example title\",\"url\":\"https://example.com\"}"
                                .to_string()
                        } else {
                            "Example title".to_string()
                        };
                        json!({ "type": "success", "result": { "type": "string", "value": value } })
                    }
                    "browsingContext.create" => json!({ "context": "ctx-2" }),
                    "browsingContext.navigate" => {
                        json!({ "navigation": "nav-1", "url": req["params"]["url"] })
                    }
                    "browsingContext.captureScreenshot" => json!({ "data": "iVBORw0KGgo=" }),
                    "browsingContext.setViewport" => json!({}),
                    "input.performActions" => json!({}),
                    "session.end" => json!({}),
                    other => json!({ "error": format!("unexpected {other}") }),
                };
                let reply = json!({ "type": "success", "id": id, "result": result });
                ws.send(Message::Text(reply.to_string().into())).unwrap();
                if method == "session.end" {
                    break;
                }
            }
            stop2.store(true, Ordering::Relaxed);
        });

        let link = EngineLink::new(port);
        let tabs = link.list_targets().unwrap();
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs[0].title, "Example title");
        let context = link.create_tab(Some("https://example.org")).unwrap();
        assert_eq!(context, "ctx-2");
        let (data, title, url) = link.snapshot("ctx-2", 800, 600).unwrap();
        assert_eq!(data, "iVBORw0KGgo=");
        assert_eq!(title, "Example title");
        assert_eq!(url, "https://example.com");
        link.perform_actions(
            "ctx-2",
            &json!([{ "type": "key", "id": "k", "actions": [] }]),
        )
        .unwrap();
        drop(link);
        server.join().unwrap();
        assert!(stop.load(Ordering::Relaxed));
    }

    #[test]
    fn engine_link_reports_offline_without_agent() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let link = EngineLink::new(port);
        let err = link.list_targets().unwrap_err();
        assert!(err.contains("cannot connect"), "unexpected error: {err}");
    }

    #[test]
    fn engine_link_tracks_load_events_find_stop_and_duplicate() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut ws = tungstenite::accept(stream).unwrap();
            let mut pending_load = false;
            loop {
                let frame = match ws.read() {
                    Ok(f) => f,
                    Err(_) => break,
                };
                let Message::Text(text) = frame else { break };
                let req: Value = serde_json::from_str(text.as_str()).unwrap();
                let id = req["id"].as_u64().unwrap();
                let method = req["method"].as_str().unwrap();
                let params = &req["params"];
                macro_rules! send_event {
                    ($event:expr, $ctx:expr) => {
                        ws.send(Message::Text(
                            json!({
                                "type": "event",
                                "method": $event,
                                "params": {
                                    "context": $ctx,
                                    "navigation": null,
                                    "url": "https://example.org",
                                    "timestamp": 1,
                                }
                            })
                            .to_string()
                            .into(),
                        ))
                        .unwrap()
                    };
                }
                let result = match method {
                    "session.new" => json!({ "sessionId": "test" }),
                    "session.subscribe" => json!({}),
                    "browsingContext.navigate" => {
                        let ctx = params["context"].as_str().unwrap();
                        send_event!("browsingContext.navigationStarted", ctx);
                        if ctx == "ctx-1" {
                            pending_load = true;
                        }
                        json!({ "navigation": "nav-1", "url": params["url"] })
                    }
                    "browsingContext.getTree" => {
                        if pending_load {
                            send_event!("browsingContext.load", "ctx-1");
                            pending_load = false;
                        }
                        json!({
                            "contexts": [
                                { "context": "ctx-1", "url": "https://example.org", "originalOpener": null, "parent": null, "children": [] }
                            ]
                        })
                    }
                    "browsingContext.create" => json!({ "context": "ctx-dup" }),
                    "script.evaluate" => {
                        let expr = params["expression"].as_str().unwrap_or("");
                        if expr.contains("JSON.stringify") {
                            let title =
                                "{\"title\":\"Example\",\"url\":\"https://example.org/page\"}";
                            json!({ "type": "success", "result": { "type": "string", "value": title } })
                        } else if expr.contains("window.find") {
                            let found = expr.contains("needle");
                            json!({ "type": "success", "result": { "type": "boolean", "value": found } })
                        } else if expr.contains("getSelection") {
                            json!({ "type": "success", "result": { "type": "boolean", "value": false } })
                        } else if expr.contains("window.stop") {
                            json!({ "type": "success", "result": { "type": "boolean", "value": true } })
                        } else {
                            json!({ "type": "success", "result": { "type": "string", "value": "Example" } })
                        }
                    }
                    other => json!({ "error": format!("unexpected {other}") }),
                };
                let reply = json!({ "type": "success", "id": id, "result": result });
                ws.send(Message::Text(reply.to_string().into())).unwrap();
            }
        });

        let link = EngineLink::new(port);
        link.navigate("ctx-1", "https://example.org").unwrap();
        assert!(link.is_loading("ctx-1"));
        let targets = link.list_targets().unwrap();
        assert_eq!(targets.len(), 1);
        assert!(!link.is_loading("ctx-1"));

        assert!(link.find("ctx-1", "needle", false, false, false).unwrap());
        assert!(!link.find("ctx-1", "", false, false, false).unwrap());

        link.navigate("ctx-1", "https://example.org").unwrap();
        assert!(link.is_loading("ctx-1"));
        link.stop_loading("ctx-1").unwrap();
        assert!(!link.is_loading("ctx-1"));

        let (new_context, url) = link.duplicate_tab("ctx-1").unwrap();
        assert_eq!(new_context, "ctx-dup");
        assert_eq!(url, "https://example.org/page");
        drop(link);
        server.join().unwrap();
    }

    #[test]
    fn engine_link_tracks_file_dialogs_and_sets_permissions() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut ws = tungstenite::accept(stream).unwrap();
            loop {
                let frame = match ws.read() {
                    Ok(f) => f,
                    Err(_) => break,
                };
                let Message::Text(text) = frame else { break };
                let req: Value = serde_json::from_str(text.as_str()).unwrap();
                let id = req["id"].as_u64().unwrap();
                let method = req["method"].as_str().unwrap();
                let params = &req["params"];
                if method == "browsingContext.getTree" {
                    ws.send(Message::Text(
                        json!({
                            "type": "event",
                            "method": "input.fileDialogOpened",
                            "params": {
                                "context": "ctx-1",
                                "element": { "sharedId": "el-1" },
                                "multiple": true
                            }
                        })
                        .to_string()
                        .into(),
                    ))
                    .unwrap();
                }
                let result = match method {
                    "session.new" => json!({ "sessionId": "test" }),
                    "session.subscribe" => json!({}),
                    "browsingContext.getTree" => json!({
                        "contexts": [
                            { "context": "ctx-1", "url": "https://example.com", "originalOpener": null, "parent": null, "children": [] }
                        ]
                    }),
                    "input.setFiles" => {
                        assert_eq!(params["context"], "ctx-1");
                        assert_eq!(params["element"]["sharedId"], "el-1");
                        assert_eq!(params["files"], json!(["C:\\tmp\\a.txt", "C:\\tmp\\b.txt"]));
                        json!({})
                    }
                    "permissions.setPermission" => {
                        assert_eq!(params["descriptor"]["name"], "geolocation");
                        assert_eq!(params["state"], "denied");
                        assert_eq!(params["origin"], "https://example.com");
                        json!({})
                    }
                    other => json!({ "error": format!("unexpected {other}") }),
                };
                let reply = json!({ "type": "success", "id": id, "result": result });
                ws.send(Message::Text(reply.to_string().into())).unwrap();
            }
        });

        let link = EngineLink::new(port);
        let dialogs = link.file_dialogs();
        assert_eq!(dialogs.len(), 1);
        assert_eq!(dialogs[0].id, "fd-1");
        assert_eq!(dialogs[0].context, "ctx-1");
        assert!(dialogs[0].multiple);
        assert!(link.accept_file_dialog("fd-1", &[]).is_err());
        let files = vec!["C:\\tmp\\a.txt".to_string(), "C:\\tmp\\b.txt".to_string()];
        link.accept_file_dialog("fd-1", &files).unwrap();
        assert!(link.accept_file_dialog("fd-1", &files).is_err());

        let dialogs = link.file_dialogs();
        assert_eq!(dialogs.len(), 1);
        assert_eq!(dialogs[0].id, "fd-2");
        link.dismiss_file_dialog("fd-2").unwrap();
        assert!(link.dismiss_file_dialog("fd-2").is_err());

        link.set_permission("https://example.com", "geolocation", "denied")
            .unwrap();
        drop(link);
        server.join().unwrap();
    }
}
