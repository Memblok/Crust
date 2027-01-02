use crate::engine::{Engine, EngineLink, GeckoEngine};
use crate::features::{classify, search_url, BrowserState, UrlbarTarget};
use crate::library::{
    host_title, is_permission_state, match_suggestions, Bookmarks, Downloads, History, Permissions,
    SessionStore, SessionTab, Suggestion, Suspended, SuspendedTab, TabFlags,
};
use crate::settings::Settings;
use crate::window::HostWindow;
use serde_json::Value;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Serializes read-modify-write cycles on the shared library JSON files.
static LIBRARY_LOCK: Mutex<()> = Mutex::new(());

pub struct Config {
    pub shell_html: String,
    pub settings_path: PathBuf,
    pub state_path: PathBuf,
    pub port: u16,
    pub rdp_port: u16,
    pub open_browser: bool,
}

pub struct ServerHandle {
    pub url: String,
    stop: Arc<AtomicBool>,
    engine: Arc<EngineLink>,
    window: Arc<HostWindow>,
}

impl ServerHandle {
    pub fn set_host_pid(&self, pid: u32) {
        self.window.set_pid(pid);
    }

    /// Re-apply Cross's icon, title and taskbar identity to the host window.
    pub fn enforce_host_identity(&self) {
        let _ = self.window.enforce_identity();
    }

    /// Shared host-window handle for the startup branding loop.
    pub fn host_window(&self) -> Arc<HostWindow> {
        Arc::clone(&self.window)
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
    pub fn close_engine(&self) {
        let _ = self.engine.close_browser();
    }
    /// Navigate the engine's startup blank tab to `url` and close any extra
    /// startup contexts, leaving exactly one clean engine tab. Returns its id.
    pub fn open_initial_tab(&self, url: &str) -> Result<String, String> {
        let targets = self.engine.list_targets()?;
        let Some(first) = targets.first() else {
            return self.engine.create_tab(Some(url));
        };
        for extra in targets.iter().skip(1) {
            let _ = self.engine.close_tab(&extra.id);
        }
        self.engine.navigate(&first.id, url)?;
        // A starting Gecko profile can add a delayed startup context after the
        // first tree read. Close those too, leaving only the requested tab.
        for _ in 0..4 {
            std::thread::sleep(std::time::Duration::from_millis(250));
            if let Ok(targets) = self.engine.list_targets() {
                for extra in targets.iter().filter(|t| t.id != first.id) {
                    let _ = self.engine.close_tab(&extra.id);
                }
            }
        }
        Ok(first.id.clone())
    }

    /// Open a saved session at startup: reuse the engine's startup tab for the
    /// first URL, open the rest as new tabs, and drop extra startup tabs.
    pub fn open_start_tabs(&self, urls: &[String]) -> Result<(), String> {
        let Some((first, rest)) = urls.split_first() else {
            return Ok(());
        };
        let first_context = self.open_initial_tab(first)?;
        let mut kept: Vec<String> = vec![first_context];
        for url in rest {
            if let Ok(context) = self.engine.create_tab(Some(url)) {
                kept.push(context);
            }
        }
        // Gecko can add a delayed startup context after the first tree read.
        for _ in 0..2 {
            std::thread::sleep(std::time::Duration::from_millis(250));
            if let Ok(targets) = self.engine.list_targets() {
                for extra in targets.iter().filter(|t| !kept.contains(&t.id)) {
                    let _ = self.engine.close_tab(&extra.id);
                }
            }
        }
        Ok(())
    }

    /// Snapshot live engine tabs to `session.json` (used on quit).
    pub fn snapshot_session(&self, path: &Path) -> Result<usize, String> {
        let tabs = snapshot_session_tabs(&self.engine)?;
        let _guard = LIBRARY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let count = tabs.len();
        SessionStore { tabs }.save(path)?;
        Ok(count)
    }
}

pub fn start(cfg: Config) -> Result<ServerHandle, String> {
    let listener = bind_port(cfg.port)?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let url = format!("http://127.0.0.1:{port}/");
    println!("Cross shell: {url}  (Ctrl+C to stop)");

    if cfg.open_browser {
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", &url])
            .spawn();
    }

    let stop = Arc::new(AtomicBool::new(false));
    let stop2 = Arc::clone(&stop);
    let shell = Arc::new(cfg.shell_html.clone());
    let engine = Arc::new(EngineLink::new(cfg.rdp_port));
    let engine_handle = Arc::clone(&engine);
    let window = Arc::new(HostWindow::new());
    let window2 = Arc::clone(&window);
    let cfg = Arc::new(Config { port, ..cfg });
    let cfg = Arc::new(cfg);
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        while !stop2.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let shell = Arc::clone(&shell);
                    let cfg = Arc::clone(&cfg);
                    let engine = Arc::clone(&engine);
                    let window = Arc::clone(&window2);
                    std::thread::spawn(move || {
                        if let Err(e) = stream.set_nonblocking(false) {
                            eprintln!("cross: request error: {e}");
                            return;
                        }
                        if let Err(e) = respond(stream, &shell, &cfg, &engine, &window) {
                            eprintln!("cross: request error: {e}");
                        }
                    });
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                Err(e) => {
                    eprintln!("cross: accept error: {e}");
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
            }
        }
    });
    Ok(ServerHandle {
        url,
        stop,
        engine: engine_handle,
        window,
    })
}

pub fn serve(cfg: Config) -> Result<(), String> {
    let handle = start(cfg)?;
    // block forever (Ctrl+C exits process)
    println!("Press Ctrl+C to stop.");
    loop {
        std::thread::sleep(std::time::Duration::from_secs(3600));
        let _ = &handle;
    }
}

fn bind_port(preferred: u16) -> Result<TcpListener, String> {
    // try preferred, then a few nearby ports
    let mut candidates = vec![preferred];
    for p in preferred + 1..=preferred + 10 {
        candidates.push(p);
    }
    if preferred != 9223 {
        candidates.push(9223);
    }
    for p in candidates {
        if let Ok(l) = TcpListener::bind(("127.0.0.1", p)) {
            return Ok(l);
        }
    }
    TcpListener::bind(("127.0.0.1", 0)).map_err(|e| format!("cannot bind local port: {e}"))
}

fn respond(
    mut stream: TcpStream,
    shell: &str,
    cfg: &Config,
    engine: &EngineLink,
    window: &HostWindow,
) -> Result<(), String> {
    let req = read_request(&mut stream)?;
    let (status, ctype, payload) = match guard_request(&req, cfg.port) {
        Some(rejected) => rejected,
        None => route(
            &req.method,
            &req.path,
            &req.body,
            cfg,
            shell,
            engine,
            window,
        ),
    };
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        415 => "Unsupported Media Type",
        500 => "Internal Server Error",
        _ => "",
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nAccess-Control-Allow-Origin: http://127.0.0.1:{}\r\nConnection: close\r\n\r\n",
        payload.len(), cfg.port
    );
    stream
        .write_all(head.as_bytes())
        .and_then(|_| stream.write_all(payload.as_bytes()))
        .map_err(|e| e.to_string())?;
    let _ = stream.flush();
    Ok(())
}

struct Request {
    method: String,
    path: String,
    host: String,
    origin: String,
    content_type: String,
    body: Vec<u8>,
}

fn guard_request(req: &Request, port: u16) -> Option<(u16, &'static str, String)> {
    if !host_is_local(&req.host, port) || !origin_is_allowed(&req.origin, port) {
        return Some((
            403,
            "application/json",
            err_json("request is not from the local shell"),
        ));
    }
    if matches!(req.method.as_str(), "POST" | "DELETE") && !is_json(&req.content_type) {
        return Some((
            415,
            "application/json",
            err_json("Content-Type must be application/json"),
        ));
    }
    None
}

fn host_is_local(host: &str, port: u16) -> bool {
    let host = host.trim().to_ascii_lowercase();
    host == "127.0.0.1"
        || host == "localhost"
        || host == format!("127.0.0.1:{port}")
        || host == format!("localhost:{port}")
}

fn origin_is_allowed(origin: &str, port: u16) -> bool {
    let origin = origin.trim();
    origin.is_empty()
        || origin.eq_ignore_ascii_case(&format!("http://127.0.0.1:{port}"))
        || origin.eq_ignore_ascii_case(&format!("http://localhost:{port}"))
}

fn is_json(content_type: &str) -> bool {
    content_type
        .split(';')
        .next()
        .map(|t| t.trim().eq_ignore_ascii_case("application/json"))
        .unwrap_or(false)
}

fn read_request(stream: &mut TcpStream) -> Result<Request, String> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let header_end = loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
        let n = stream.read(&mut chunk).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("connection closed before headers".to_string());
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() > 64 * 1024 {
            return Err("request headers too large".to_string());
        }
    };

    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head.lines();
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("/").to_string();

    let mut content_length = 0usize;
    let mut host = String::new();
    let mut origin = String::new();
    let mut content_type = String::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let v = v.trim();
            if k.eq_ignore_ascii_case("content-length") {
                content_length = v.parse().unwrap_or(0);
            } else if k.eq_ignore_ascii_case("host") {
                host = v.to_string();
            } else if k.eq_ignore_ascii_case("origin") {
                origin = v.to_string();
            } else if k.eq_ignore_ascii_case("content-type") {
                content_type = v.to_string();
            }
        }
    }

    let mut body = buf[header_end + 4..].to_vec();
    while body.len() < content_length {
        let n = stream.read(&mut chunk).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
        if body.len() > 1024 * 1024 {
            return Err("request body too large".to_string());
        }
    }
    body.truncate(content_length);
    Ok(Request {
        method,
        path,
        host,
        origin,
        content_type,
        body,
    })
}

fn route(
    method: &str,
    path: &str,
    body: &[u8],
    cfg: &Config,
    shell: &str,
    engine: &EngineLink,
    window: &HostWindow,
) -> (u16, &'static str, String) {
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    match (method, path) {
        ("GET", "/") => (200, "text/html; charset=utf-8", shell.to_string()),
        ("GET", "/api/settings") => {
            let s = Settings::load(&cfg.settings_path);
            (
                200,
                "application/json",
                serde_json::to_string(&s).unwrap_or_else(|_| "{}".to_string()),
            )
        }
        ("POST", "/api/settings") => update_settings(body, cfg),
        ("GET", "/api/status") => (200, "application/json", status_json(engine)),
        ("GET", "/api/tabs") => (200, "application/json", tabs_json(cfg, engine)),
        ("GET", "/api/view") => (200, "application/json", view_json(query, engine)),
        ("POST", "/api/open") => open_json(body, cfg, engine),
        ("POST", "/api/navigate") => (200, "application/json", navigate_json(body, cfg, engine)),
        ("POST", "/api/input") => (200, "application/json", input_json(body, engine)),
        ("POST", "/api/close") => (200, "application/json", close_json(body, cfg, engine)),
        ("POST", "/api/window") => (200, "application/json", window_json(body, window)),
        ("GET", "/api/history") => history_json(query, cfg),
        ("DELETE", "/api/history") => history_delete_json(query, cfg),
        ("GET", "/api/bookmarks") => bookmarks_json(cfg),
        ("POST", "/api/bookmarks") => bookmarks_post(body, cfg),
        ("GET", "/api/downloads") => downloads_json(cfg),
        ("POST", "/api/downloads") => downloads_post(body, cfg),
        ("POST", "/api/find") => find_json(body, engine),
        ("POST", "/api/stop") => stop_json(body, engine),
        ("POST", "/api/duplicate") => duplicate_json(body, engine),
        ("POST", "/api/pin") => tab_flag_json(body, cfg, "pin"),
        ("POST", "/api/mute") => tab_flag_json(body, cfg, "mute"),
        ("GET", "/api/suggest") => suggest_json(query, cfg),
        ("GET", "/api/session") => session_json(cfg),
        ("POST", "/api/session") => session_post(body, cfg, engine),
        ("GET", "/api/suspend") => suspend_json(cfg),
        ("POST", "/api/suspend") => suspend_post(body, cfg, engine),
        ("GET", "/api/file-picker") => file_picker_json(engine),
        ("POST", "/api/file-picker") => file_picker_post(body, engine),
        ("GET", "/api/permission") => permission_json(cfg),
        ("POST", "/api/permission") => permission_post(body, cfg, engine),
        _ => (404, "text/plain; charset=utf-8", "not found".to_string()),
    }
}

fn update_settings(body: &[u8], cfg: &Config) -> (u16, &'static str, String) {
    let value: serde_json::Value = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(e) => return (400, "application/json", err_json(&format!("bad JSON: {e}"))),
    };
    let obj = match value.as_object() {
        Some(o) => o,
        None => {
            return (
                400,
                "application/json",
                err_json("settings must be a JSON object"),
            )
        }
    };
    let mut s = Settings::load(&cfg.settings_path);
    for (key, val) in obj {
        let text = match val {
            serde_json::Value::String(text) => text.clone(),
            other => other.to_string(),
        };
        if let Err(e) = s.set(key, &text) {
            return (400, "application/json", err_json(&e));
        }
    }
    if let Err(e) = s.save(&cfg.settings_path) {
        return (
            500,
            "application/json",
            err_json(&format!("cannot write settings: {e}")),
        );
    }
    (
        200,
        "application/json",
        serde_json::to_string(&s).unwrap_or_else(|_| "{}".to_string()),
    )
}

fn status_json(engine: &EngineLink) -> String {
    match engine.context_count() {
        Ok(tabs) => serde_json::json!({"engine": "connected", "tabs": tabs}).to_string(),
        Err(_) => serde_json::json!({"engine": "offline", "tabs": 0}).to_string(),
    }
}

fn library_path(cfg: &Config, name: &str) -> PathBuf {
    cfg.settings_path.with_file_name(name)
}

fn tabs_json(cfg: &Config, engine: &EngineLink) -> String {
    match engine.list_targets() {
        Ok(targets) => {
            let flags = TabFlags::load(&library_path(cfg, "tab-flags.json"));
            let tabs: Vec<serde_json::Value> = targets
                .iter()
                .map(|t| {
                    serde_json::json!({
                        "id": t.id,
                        "title": t.title,
                        "url": t.url,
                        "type": t.r#type,
                        "opener": t.opener,
                        "pinned": flags.is_pinned(&t.id),
                        "muted": flags.is_muted(&t.id),
                        "loading": engine.is_loading(&t.id),
                    })
                })
                .collect();
            serde_json::json!({"ok": true, "tabs": tabs}).to_string()
        }
        Err(e) => serde_json::json!({"ok": false, "error": e, "tabs": []}).to_string(),
    }
}

fn query_param<'a>(query: &'a str, key: &str) -> Option<&'a str> {
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        (k == key).then_some(v)
    })
}

fn parse_json(body: &[u8]) -> Result<serde_json::Value, (u16, &'static str, String)> {
    serde_json::from_slice(body)
        .map_err(|e| (400, "application/json", err_json(&format!("bad JSON: {e}"))))
}

fn view_json(query: &str, engine: &EngineLink) -> String {
    let Some(context) = query_param(query, "context").filter(|c| !c.is_empty()) else {
        return serde_json::json!({"ok": false, "error": "missing context"}).to_string();
    };
    let width = query_param(query, "w")
        .and_then(|v| v.parse().ok())
        .unwrap_or(800);
    let height = query_param(query, "h")
        .and_then(|v| v.parse().ok())
        .unwrap_or(600);
    match engine.snapshot(context, width, height) {
        Ok((data, title, url)) => serde_json::json!({
            "ok": true,
            "context": context,
            "dataUrl": format!("data:image/png;base64,{data}"),
            "title": title,
            "url": url,
            "loading": engine.is_loading(context),
        })
        .to_string(),
        Err(e) => serde_json::json!({"ok": false, "error": e}).to_string(),
    }
}

fn navigate_json(body: &[u8], cfg: &Config, engine: &EngineLink) -> String {
    let value = match parse_json(body) {
        Ok(v) => v,
        Err((_, _, msg)) => return msg,
    };
    let Some(context) = value
        .get("context")
        .and_then(|v| v.as_str())
        .filter(|c| !c.is_empty())
    else {
        return serde_json::json!({"ok": false, "error": "missing context"}).to_string();
    };
    let action = value.get("action").and_then(|v| v.as_str()).unwrap_or("");
    let mut visited = None;
    let result = match action {
        "back" => engine.traverse_history(context, -1),
        "forward" => engine.traverse_history(context, 1),
        "reload" => engine.reload(context),
        "navigate" => {
            let url = value
                .get("url")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if url.is_empty() {
                return serde_json::json!({"ok": false, "error": "missing url"}).to_string();
            }
            match engine.navigate(context, url) {
                Ok(_) => {
                    visited = Some(url.to_string());
                    Ok(())
                }
                Err(e) => Err(e),
            }
        }
        other => Err(format!("unknown navigation action '{other}'")),
    };
    match result {
        Ok(()) => {
            if let Some(url) = visited {
                record_history(cfg, &url);
            }
            serde_json::json!({"ok": true, "loading": engine.is_loading(context)}).to_string()
        }
        Err(e) => serde_json::json!({"ok": false, "error": e}).to_string(),
    }
}

fn input_json(body: &[u8], engine: &EngineLink) -> String {
    let value = match parse_json(body) {
        Ok(v) => v,
        Err((_, _, msg)) => return msg,
    };
    let Some(context) = value
        .get("context")
        .and_then(|v| v.as_str())
        .filter(|c| !c.is_empty())
    else {
        return serde_json::json!({"ok": false, "error": "missing context"}).to_string();
    };
    let Some(actions) = value.get("actions").filter(|v| v.is_array()) else {
        return serde_json::json!({"ok": false, "error": "actions must be an array"}).to_string();
    };
    // Wheel and keyboard actions land on the engine window's focused tab, so
    // bring the target tab forward first when the shell asks for it.
    if value
        .get("activate")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        let _ = engine.activate(context);
    }
    match engine.perform_actions(context, actions) {
        Ok(()) => serde_json::json!({"ok": true}).to_string(),
        Err(e) => serde_json::json!({"ok": false, "error": e}).to_string(),
    }
}

fn close_json(body: &[u8], cfg: &Config, engine: &EngineLink) -> String {
    let value = match parse_json(body) {
        Ok(v) => v,
        Err((_, _, msg)) => return msg,
    };
    let Some(context) = value
        .get("context")
        .and_then(|v| v.as_str())
        .filter(|c| !c.is_empty())
    else {
        return serde_json::json!({"ok": false, "error": "missing context"}).to_string();
    };
    match engine.close_tab(context) {
        Ok(()) => {
            let _guard = LIBRARY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let path = library_path(cfg, "tab-flags.json");
            let mut flags = TabFlags::load(&path);
            if flags.is_pinned(context) || flags.is_muted(context) {
                flags.forget(context);
                let _ = flags.save(&path);
            }
            serde_json::json!({"ok": true}).to_string()
        }
        Err(e) => serde_json::json!({"ok": false, "error": e}).to_string(),
    }
}

fn window_json(body: &[u8], window: &HostWindow) -> String {
    let value = match parse_json(body) {
        Ok(v) => v,
        Err((_, _, msg)) => return msg,
    };
    let action = value.get("action").and_then(|v| v.as_str()).unwrap_or("");
    let result = match action {
        "minimize" => window.minimize(),
        "close" => window.close(),
        other => Err(format!("unknown window action '{other}'")),
    };
    match result {
        Ok(()) => serde_json::json!({"ok": true}).to_string(),
        Err(e) => serde_json::json!({"ok": false, "error": e}).to_string(),
    }
}

fn err_json(msg: &str) -> String {
    serde_json::json!({ "error": msg }).to_string()
}

fn json_ok(value: serde_json::Value) -> (u16, &'static str, String) {
    (200, "application/json", value.to_string())
}

fn json_err(msg: &str) -> (u16, &'static str, String) {
    (
        200,
        "application/json",
        serde_json::json!({"ok": false, "error": msg}).to_string(),
    )
}

fn record_history(cfg: &Config, url: &str) {
    let url = url.trim();
    if url.is_empty() {
        return;
    }
    let _guard = LIBRARY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = library_path(cfg, "history.json");
    let mut history = History::load(&path);
    history.add(url, "");
    let _ = history.save(&path);
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => match (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                (Some(high), Some(low)) => {
                    out.push((high << 4) | low);
                    i += 3;
                }
                _ => {
                    out.push(b'%');
                    i += 1;
                }
            },
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn history_json(query: &str, cfg: &Config) -> (u16, &'static str, String) {
    let q = query_param(query, "q")
        .map(percent_decode)
        .unwrap_or_default();
    let limit = query_param(query, "limit")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(200)
        .clamp(1, 1000);
    let history = History::load(&library_path(cfg, "history.json"));
    let entries = history.recent(&q, limit);
    let count = entries.len();
    json_ok(serde_json::json!({"ok": true, "count": count, "entries": entries}))
}

fn history_delete_json(query: &str, cfg: &Config) -> (u16, &'static str, String) {
    let _guard = LIBRARY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = library_path(cfg, "history.json");
    let mut history = History::load(&path);
    if let Some(raw) = query_param(query, "id") {
        let Ok(id) = raw.parse::<u64>() else {
            return json_err("bad history id");
        };
        if !history.remove(id) {
            return json_err(&format!("no history entry {id}"));
        }
        if let Err(e) = history.save(&path) {
            return json_err(&format!("cannot write history: {e}"));
        }
        return json_ok(serde_json::json!({"ok": true, "removed": 1}));
    }
    let removed = history.clear();
    if let Err(e) = history.save(&path) {
        return json_err(&format!("cannot write history: {e}"));
    }
    json_ok(serde_json::json!({"ok": true, "removed": removed}))
}

fn bookmarks_json(cfg: &Config) -> (u16, &'static str, String) {
    let store = Bookmarks::load(&library_path(cfg, "bookmarks.json"));
    let bookmarks = store.list();
    let count = bookmarks.len();
    json_ok(serde_json::json!({"ok": true, "count": count, "bookmarks": bookmarks}))
}

fn bookmarks_post(body: &[u8], cfg: &Config) -> (u16, &'static str, String) {
    let _guard = LIBRARY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let value = match parse_json(body) {
        Ok(v) => v,
        Err(rejected) => return rejected,
    };
    let path = library_path(cfg, "bookmarks.json");
    let mut store = Bookmarks::load(&path);
    let action = value.get("action").and_then(Value::as_str).unwrap_or("");
    let result: Result<Value, String> = match action {
        "add" => (|| {
            let url = value.get("url").and_then(Value::as_str).unwrap_or("");
            if url.trim().is_empty() {
                return Err("missing url".to_string());
            }
            let title = value.get("title").and_then(Value::as_str).unwrap_or("");
            let folder = value.get("folder").and_then(Value::as_str).unwrap_or("");
            let mark = store
                .add(url, title, folder)
                .ok_or_else(|| "missing url".to_string())?;
            store.save(&path)?;
            Ok(serde_json::json!({"ok": true, "bookmark": mark}))
        })(),
        "update" => (|| {
            let id = value
                .get("id")
                .and_then(Value::as_u64)
                .ok_or_else(|| "missing id".to_string())?;
            let url = value.get("url").and_then(Value::as_str);
            let title = value.get("title").and_then(Value::as_str);
            let folder = value.get("folder").and_then(Value::as_str);
            let mark = store
                .update(id, url, title, folder)
                .ok_or_else(|| format!("no bookmark {id}"))?;
            store.save(&path)?;
            Ok(serde_json::json!({"ok": true, "bookmark": mark}))
        })(),
        "remove" => (|| {
            let id = value
                .get("id")
                .and_then(Value::as_u64)
                .ok_or_else(|| "missing id".to_string())?;
            if !store.remove(id) {
                return Err(format!("no bookmark {id}"));
            }
            store.save(&path)?;
            Ok(serde_json::json!({"ok": true, "removed": true}))
        })(),
        other => Err(format!("unknown bookmark action '{other}'")),
    };
    match result {
        Ok(v) => json_ok(v),
        Err(e) => json_err(&e),
    }
}

fn downloads_json(cfg: &Config) -> (u16, &'static str, String) {
    let store = Downloads::load(&library_path(cfg, "downloads.json"));
    let downloads = store.list();
    let count = downloads.len();
    json_ok(serde_json::json!({"ok": true, "count": count, "downloads": downloads}))
}

fn downloads_post(body: &[u8], cfg: &Config) -> (u16, &'static str, String) {
    let _guard = LIBRARY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let value = match parse_json(body) {
        Ok(v) => v,
        Err(rejected) => return rejected,
    };
    let path = library_path(cfg, "downloads.json");
    let mut store = Downloads::load(&path);
    let action = value.get("action").and_then(Value::as_str).unwrap_or("");
    match action {
        "add" => {
            let url = value.get("url").and_then(Value::as_str).unwrap_or("");
            let filename = value.get("filename").and_then(Value::as_str).unwrap_or("");
            let save_path = value.get("path").and_then(Value::as_str).unwrap_or("");
            let status = value.get("status").and_then(Value::as_str).unwrap_or("");
            let received = value
                .get("received_bytes")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let total = value
                .get("total_bytes")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let item = match store.add(url, filename, save_path, status, received, total) {
                Ok(item) => item,
                Err(e) => return json_err(&e),
            };
            if let Err(e) = store.save(&path) {
                return json_err(&format!("cannot write downloads: {e}"));
            }
            json_ok(serde_json::json!({"ok": true, "download": item}))
        }
        "update" | "status" | "pause" | "resume" | "cancel" | "complete" | "fail" => {
            let Some(id) = value.get("id").and_then(Value::as_u64) else {
                return json_err("missing id");
            };
            let status = match action {
                "pause" => "paused",
                "resume" => "in_progress",
                "cancel" => "cancelled",
                "complete" => "completed",
                "fail" => "failed",
                _ => value.get("status").and_then(Value::as_str).unwrap_or(""),
            };
            if status.trim().is_empty() {
                return json_err("missing status");
            }
            let item = match store.update_status(id, status) {
                Ok(item) => item,
                Err(e) => return json_err(&e),
            };
            if let Err(e) = store.save(&path) {
                return json_err(&format!("cannot write downloads: {e}"));
            }
            json_ok(serde_json::json!({"ok": true, "download": item}))
        }
        "remove" => {
            let Some(id) = value.get("id").and_then(Value::as_u64) else {
                return json_err("missing id");
            };
            if !store.remove(id) {
                return json_err(&format!("no download {id}"));
            }
            if let Err(e) = store.save(&path) {
                return json_err(&format!("cannot write downloads: {e}"));
            }
            json_ok(serde_json::json!({"ok": true, "removed": true}))
        }
        "clear" => {
            let removed = store.items.len();
            store.items.clear();
            if let Err(e) = store.save(&path) {
                return json_err(&format!("cannot write downloads: {e}"));
            }
            json_ok(serde_json::json!({"ok": true, "removed": removed}))
        }
        other => json_err(&format!("unknown download action '{other}'")),
    }
}

fn find_json(body: &[u8], engine: &EngineLink) -> (u16, &'static str, String) {
    let value = match parse_json(body) {
        Ok(v) => v,
        Err(rejected) => return rejected,
    };
    let Some(context) = value
        .get("context")
        .and_then(Value::as_str)
        .filter(|c| !c.is_empty())
    else {
        return json_err("missing context");
    };
    let query = value.get("query").and_then(Value::as_str).unwrap_or("");
    let flag = |key: &str| value.get(key).and_then(Value::as_bool).unwrap_or(false);
    match engine.find(
        context,
        query,
        flag("backwards"),
        flag("caseSensitive"),
        flag("wholeWord"),
    ) {
        Ok(found) => json_ok(serde_json::json!({"ok": true, "found": found})),
        Err(e) => json_err(&e),
    }
}

fn stop_json(body: &[u8], engine: &EngineLink) -> (u16, &'static str, String) {
    let value = match parse_json(body) {
        Ok(v) => v,
        Err(rejected) => return rejected,
    };
    let Some(context) = value
        .get("context")
        .and_then(Value::as_str)
        .filter(|c| !c.is_empty())
    else {
        return json_err("missing context");
    };
    match engine.stop_loading(context) {
        Ok(()) => json_ok(serde_json::json!({"ok": true, "stopped": true, "loading": false})),
        Err(e) => json_err(&e),
    }
}

fn duplicate_json(body: &[u8], engine: &EngineLink) -> (u16, &'static str, String) {
    let value = match parse_json(body) {
        Ok(v) => v,
        Err(rejected) => return rejected,
    };
    let Some(context) = value
        .get("context")
        .and_then(Value::as_str)
        .filter(|c| !c.is_empty())
    else {
        return json_err("missing context");
    };
    match engine.duplicate_tab(context) {
        Ok((new_context, url)) => json_ok(serde_json::json!({
            "ok": true,
            "context": new_context,
            "source": context,
            "url": url,
        })),
        Err(e) => json_err(&e),
    }
}

fn tab_flag_json(body: &[u8], cfg: &Config, kind: &str) -> (u16, &'static str, String) {
    let _guard = LIBRARY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let value = match parse_json(body) {
        Ok(v) => v,
        Err(rejected) => return rejected,
    };
    let Some(context) = value
        .get("context")
        .and_then(Value::as_str)
        .filter(|c| !c.is_empty())
    else {
        return json_err("missing context");
    };
    let path = library_path(cfg, "tab-flags.json");
    let mut flags = TabFlags::load(&path);
    let (field, current) = if kind == "pin" {
        ("pinned", flags.is_pinned(context))
    } else {
        ("muted", flags.is_muted(context))
    };
    let enabled = value
        .get(field)
        .and_then(Value::as_bool)
        .unwrap_or(!current);
    if kind == "pin" {
        flags.set_pinned(context, enabled);
    } else {
        flags.set_muted(context, enabled);
    }
    if let Err(e) = flags.save(&path) {
        return json_err(&format!("cannot write tab flags: {e}"));
    }
    if kind == "pin" {
        json_ok(serde_json::json!({"ok": true, "context": context, "pinned": enabled}))
    } else {
        json_ok(serde_json::json!({"ok": true, "context": context, "muted": enabled}))
    }
}

/// Live engine tabs as a session snapshot, skipping blank startup pages.
fn snapshot_session_tabs(engine: &EngineLink) -> Result<Vec<SessionTab>, String> {
    let targets = engine.list_targets()?;
    Ok(targets
        .into_iter()
        .filter(|t| {
            let url = t.url.trim();
            !url.is_empty() && url != "about:blank"
        })
        .map(|t| {
            let title = if t.title.trim().is_empty() {
                host_title(&t.url)
            } else {
                t.title.trim().to_string()
            };
            SessionTab { title, url: t.url }
        })
        .collect())
}

fn suggest_json(query: &str, cfg: &Config) -> (u16, &'static str, String) {
    let q = query_param(query, "q")
        .map(percent_decode)
        .unwrap_or_default();
    let limit = query_param(query, "limit")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(8)
        .clamp(1, 20);
    let trimmed = q.trim();
    if trimmed.is_empty() {
        return json_ok(serde_json::json!({"ok": true, "query": trimmed, "suggestions": []}));
    }
    let bookmarks = Bookmarks::load(&library_path(cfg, "bookmarks.json"));
    let history = History::load(&library_path(cfg, "history.json"));
    let mut suggestions = match_suggestions(&bookmarks, &history, trimmed);
    suggestions.truncate(limit);
    if suggestions.len() < limit {
        let s = Settings::load(&cfg.settings_path);
        let tail = match classify(trimmed) {
            UrlbarTarget::Url(url) => Suggestion {
                kind: "url".to_string(),
                title: url.clone(),
                url,
            },
            UrlbarTarget::Search(encoded) => Suggestion {
                kind: "search".to_string(),
                title: format!("Search for {trimmed}"),
                url: search_url(&encoded, &s.search_template),
            },
        };
        if !suggestions.iter().any(|item| item.url == tail.url) {
            suggestions.push(tail);
        }
    }
    json_ok(serde_json::json!({"ok": true, "query": trimmed, "suggestions": suggestions}))
}

fn session_json(cfg: &Config) -> (u16, &'static str, String) {
    let s = Settings::load(&cfg.settings_path);
    let store = SessionStore::load(&library_path(cfg, "session.json"));
    let count = store.tabs.len();
    json_ok(serde_json::json!({
        "ok": true,
        "restore_session_on_start": s.restore_session_on_start,
        "confirm_before_quit": s.confirm_before_quit,
        "saved": {"tabs": store.tabs, "count": count},
    }))
}

fn session_post(body: &[u8], cfg: &Config, engine: &EngineLink) -> (u16, &'static str, String) {
    let value = match parse_json(body) {
        Ok(v) => v,
        Err(rejected) => return rejected,
    };
    let action = value.get("action").and_then(Value::as_str).unwrap_or("");
    let path = library_path(cfg, "session.json");
    match action {
        "save" => {
            let tabs = match snapshot_session_tabs(engine) {
                Ok(tabs) => tabs,
                Err(e) => return json_err(&format!("cannot snapshot session: {e}")),
            };
            let count = tabs.len();
            {
                let _guard = LIBRARY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                if let Err(e) = (SessionStore { tabs: tabs.clone() }).save(&path) {
                    return json_err(&format!("cannot save session: {e}"));
                }
            }
            json_ok(serde_json::json!({
                "ok": true,
                "saved": count,
                "tabs": tabs,
            }))
        }
        "restore" => {
            let stored = {
                let _guard = LIBRARY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                SessionStore::load(&path).tabs
            };
            let mut restored: Vec<Value> = Vec::new();
            let mut failed: Vec<Value> = Vec::new();
            let mut remaining: Vec<SessionTab> = Vec::new();
            for tab in stored {
                if tab.url.trim().is_empty() {
                    failed.push(serde_json::json!({
                        "url": tab.url.clone(),
                        "error": "empty url",
                    }));
                    remaining.push(tab);
                    continue;
                }
                match engine.create_tab(Some(&tab.url)) {
                    Ok(context) => restored.push(serde_json::json!({
                        "context": context,
                        "title": tab.title,
                        "url": tab.url,
                    })),
                    Err(e) => {
                        failed.push(serde_json::json!({
                            "url": tab.url.clone(),
                            "error": e,
                        }));
                        remaining.push(tab);
                    }
                }
            }
            {
                let _guard = LIBRARY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                if let Err(e) = (SessionStore {
                    tabs: remaining.clone(),
                })
                .save(&path)
                {
                    return json_err(&format!("cannot save session: {e}"));
                }
            }
            let failed_count = failed.len();
            let count = restored.len();
            let mut resp = serde_json::json!({
                "ok": failed_count == 0,
                "restored": restored,
                "failed": failed,
                "count": count,
            });
            if failed_count > 0 {
                resp["error"] =
                    serde_json::json!(format!("could not restore {failed_count} saved tab(s)"));
            }
            (200, "application/json", resp.to_string())
        }
        "clear" => {
            let _guard = LIBRARY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            if let Err(e) = SessionStore::clear(&path) {
                return json_err(&format!("cannot clear session: {e}"));
            }
            json_ok(serde_json::json!({"ok": true, "cleared": true}))
        }
        other => json_err(&format!("unknown session action '{other}'")),
    }
}

fn suspend_json(cfg: &Config) -> (u16, &'static str, String) {
    let suspended = Suspended::load(&library_path(cfg, "suspended.json"));
    let list = suspended.list();
    let count = list.len();
    let workspaces: Vec<Value> = list
        .into_iter()
        .map(|w| {
            let tabs = w.tabs.len();
            serde_json::json!({"workspace": w.workspace, "count": tabs, "tabs": w.tabs})
        })
        .collect();
    json_ok(serde_json::json!({"ok": true, "count": count, "workspaces": workspaces}))
}

fn suspend_post(body: &[u8], cfg: &Config, engine: &EngineLink) -> (u16, &'static str, String) {
    let value = match parse_json(body) {
        Ok(v) => v,
        Err(rejected) => return rejected,
    };
    let action = value.get("action").and_then(Value::as_str).unwrap_or("");
    if action != "suspend" && action != "resume" {
        return json_err(&format!("unknown suspend action '{action}'"));
    }
    let Some(workspace) = value
        .get("workspace")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|w| !w.is_empty())
    else {
        return json_err("missing workspace");
    };
    let workspace = workspace.to_string();
    let path = library_path(cfg, "suspended.json");
    match action {
        "suspend" => {
            let Some(items) = value.get("contexts").and_then(Value::as_array) else {
                return json_err("missing contexts");
            };
            let mut contexts: Vec<String> = Vec::new();
            for item in items {
                match item.as_str().map(str::trim).filter(|c| !c.is_empty()) {
                    Some(context) => {
                        if !contexts.iter().any(|c| c == context) {
                            contexts.push(context.to_string());
                        }
                    }
                    None => return json_err("contexts must contain non-empty strings"),
                }
            }
            if contexts.is_empty() {
                return json_err("missing contexts");
            }
            let targets = match engine.list_targets() {
                Ok(targets) => targets,
                Err(e) => return json_err(&format!("cannot read tabs: {e}")),
            };
            let mut closed_tabs: Vec<SuspendedTab> = Vec::new();
            let mut failed: Vec<Value> = Vec::new();
            for context in &contexts {
                let Some(target) = targets.iter().find(|t| &t.id == context) else {
                    failed.push(serde_json::json!({
                        "context": context,
                        "error": "no such live tab",
                    }));
                    continue;
                };
                let url = target.url.trim();
                if url.is_empty() {
                    failed.push(serde_json::json!({
                        "context": context,
                        "error": "tab has no restorable URL",
                    }));
                    continue;
                }
                match engine.close_tab(context) {
                    Ok(()) => {
                        let title = if target.title.trim().is_empty() {
                            host_title(url)
                        } else {
                            target.title.trim().to_string()
                        };
                        closed_tabs.push(SuspendedTab {
                            title,
                            url: url.to_string(),
                        });
                    }
                    Err(e) => failed.push(serde_json::json!({
                        "context": context,
                        "error": e,
                    })),
                }
            }
            let failed_count = failed.len();
            if closed_tabs.is_empty() {
                let resp = serde_json::json!({
                    "ok": false,
                    "error": format!("could not suspend {failed_count} tab(s)"),
                    "workspace": workspace,
                    "count": 0,
                    "suspended": [],
                    "failed": failed,
                });
                return (200, "application/json", resp.to_string());
            }
            let merged = {
                let _guard = LIBRARY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                let mut suspended = Suspended::load(&path);
                let merged = suspended.merge_suspended(&workspace, &closed_tabs);
                if let Err(e) = suspended.save(&path) {
                    return json_err(&format!("cannot save suspend: {e}"));
                }
                merged
            };
            let mut resp = serde_json::json!({
                "ok": failed_count == 0,
                "workspace": workspace,
                "count": merged.len(),
                "suspended": merged,
                "failed": failed,
            });
            if failed_count > 0 {
                resp["error"] = serde_json::json!(format!(
                    "could not suspend {failed_count} of {} tab(s)",
                    contexts.len()
                ));
            }
            (200, "application/json", resp.to_string())
        }
        "resume" => {
            let tabs = {
                let _guard = LIBRARY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                let mut suspended = Suspended::load(&path);
                if !suspended
                    .workspaces
                    .iter()
                    .any(|w| w.workspace == workspace)
                {
                    return json_err(&format!("no suspended workspace '{workspace}'"));
                }
                suspended.take(&workspace)
            };
            let mut restored: Vec<Value> = Vec::new();
            let mut failed: Vec<Value> = Vec::new();
            let mut remaining: Vec<SuspendedTab> = Vec::new();
            for tab in tabs {
                match engine.create_tab(Some(&tab.url)) {
                    Ok(context) => restored.push(serde_json::json!({
                        "context": context,
                        "title": tab.title,
                        "url": tab.url,
                    })),
                    Err(e) => {
                        failed.push(serde_json::json!({
                            "url": tab.url.clone(),
                            "error": e,
                        }));
                        remaining.push(tab);
                    }
                }
            }
            {
                let _guard = LIBRARY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                let mut suspended = Suspended::load(&path);
                suspended.put_remaining(&workspace, &remaining);
                if let Err(e) = suspended.save(&path) {
                    return json_err(&format!("cannot save suspend: {e}"));
                }
            }
            let failed_count = failed.len();
            let count = restored.len();
            let mut resp = serde_json::json!({
                "ok": failed_count == 0,
                "workspace": workspace,
                "count": count,
                "restored": restored,
                "failed": failed,
            });
            if failed_count > 0 {
                resp["error"] =
                    serde_json::json!(format!("could not reopen {failed_count} saved tab(s)"));
            }
            (200, "application/json", resp.to_string())
        }
        _ => unreachable!(),
    }
}

fn file_picker_json(engine: &EngineLink) -> (u16, &'static str, String) {
    let dialogs = engine.file_dialogs();
    let count = dialogs.len();
    let entries: Vec<Value> = dialogs
        .iter()
        .map(|d| serde_json::json!({"id": d.id, "context": d.context, "multiple": d.multiple}))
        .collect();
    json_ok(serde_json::json!({"ok": true, "count": count, "dialogs": entries}))
}

fn file_picker_post(body: &[u8], engine: &EngineLink) -> (u16, &'static str, String) {
    let value = match parse_json(body) {
        Ok(v) => v,
        Err(rejected) => return rejected,
    };
    let action = value.get("action").and_then(Value::as_str).unwrap_or("");
    let id = value
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if id.is_empty() {
        return json_err("missing id");
    }
    match action {
        "accept" => {
            let Some(items) = value.get("files").and_then(Value::as_array) else {
                return json_err("missing files");
            };
            let mut files: Vec<String> = Vec::new();
            for item in items {
                match item.as_str().filter(|f| !f.trim().is_empty()) {
                    Some(file) => files.push(file.to_string()),
                    None => return json_err("files must be non-empty strings"),
                }
            }
            if files.is_empty() {
                return json_err("missing files");
            }
            match engine.accept_file_dialog(id, &files) {
                Ok(dialog) => json_ok(serde_json::json!({
                    "ok": true,
                    "accepted": true,
                    "id": dialog.id,
                    "context": dialog.context,
                    "files": files,
                })),
                Err(e) => json_err(&e),
            }
        }
        "dismiss" => match engine.dismiss_file_dialog(id) {
            Ok(dialog) => json_ok(serde_json::json!({
                "ok": true,
                "dismissed": true,
                "id": dialog.id,
            })),
            Err(e) => json_err(&e),
        },
        other => json_err(&format!("unknown file-picker action '{other}'")),
    }
}

fn permission_json(cfg: &Config) -> (u16, &'static str, String) {
    let perms = Permissions::load(&library_path(cfg, "permissions.json"));
    let rules = perms.list();
    let count = rules.len();
    json_ok(serde_json::json!({"ok": true, "count": count, "rules": rules}))
}

fn permission_post(body: &[u8], cfg: &Config, engine: &EngineLink) -> (u16, &'static str, String) {
    let value = match parse_json(body) {
        Ok(v) => v,
        Err(rejected) => return rejected,
    };
    let action = value.get("action").and_then(Value::as_str).unwrap_or("");
    if action != "set" {
        return json_err(&format!("unknown permission action '{action}'"));
    }
    let origin = value
        .get("origin")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let permission = value
        .get("permission")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let state = value
        .get("state")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if origin.is_empty() || !origin.contains("://") {
        return json_err("invalid origin");
    }
    if permission.is_empty() || permission.chars().any(char::is_whitespace) {
        return json_err("missing permission");
    }
    if !is_permission_state(state) {
        return json_err(&format!("unknown permission state '{state}'"));
    }
    if let Err(e) = engine.set_permission(origin, permission, state) {
        return json_err(&format!("cannot set permission: {e}"));
    }
    let _guard = LIBRARY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = library_path(cfg, "permissions.json");
    let mut perms = Permissions::load(&path);
    if let Err(e) = perms.set(origin, permission, state) {
        return json_err(&e);
    }
    if let Err(e) = perms.save(&path) {
        return json_err(&format!("cannot save permissions: {e}"));
    }
    json_ok(serde_json::json!({
        "ok": true,
        "rule": {"origin": origin, "permission": permission, "state": state},
    }))
}

fn open_json(body: &[u8], cfg: &Config, engine: &EngineLink) -> (u16, &'static str, String) {
    let value = match parse_json(body) {
        Ok(v) => v,
        Err(rejected) => return rejected,
    };
    let input = value
        .get("url")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if input.is_empty() {
        return (400, "application/json", err_json("missing url"));
    }
    let s = Settings::load(&cfg.settings_path);
    let mut state = BrowserState::load(&cfg.state_path);
    let url = match classify(input) {
        UrlbarTarget::Url(u) => u,
        UrlbarTarget::Search(q) => search_url(&q, &s.search_template),
    };
    let binary = match crate::resolve_gecko_binary(&s) {
        Ok(binary) => binary,
        Err(e) => {
            return (
                200,
                "application/json",
                serde_json::json!({"ok": false, "error": e}).to_string(),
            );
        }
    };
    let gecko = GeckoEngine {
        binary,
        remote_debugging_port: s.remote_debugging_port,
    };

    // Navigating a tab that already has an engine context keeps its history.
    if let Some(context) = value
        .get("context")
        .and_then(|v| v.as_str())
        .filter(|c| !c.is_empty())
    {
        if let Ok(final_url) = engine.navigate(context, &url) {
            state.record_visit(&url);
            record_history(cfg, &url);
            let _ = state.save(&cfg.state_path);
            return (
                200,
                "application/json",
                serde_json::json!({
                    "ok": true,
                    "context": context,
                    "url": final_url,
                    "message": format!("navigated in running engine: {final_url}"),
                })
                .to_string(),
            );
        }
    }

    let msg = match engine.create_tab(Some(&url)) {
        Ok(context) => {
            let id = state.open_tab(&url, "default");
            state.set_engine_id(id, &context);
            state.record_visit(&url);
            record_history(cfg, &url);
            let _ = state.save(&cfg.state_path);
            return (
                200,
                "application/json",
                serde_json::json!({
                    "ok": true,
                    "context": context,
                    "url": url,
                    "message": format!("opened in running engine: {url}"),
                })
                .to_string(),
            );
        }
        Err(create_err) => {
            // Never launch a second engine on the same profile/port when one
            // is already running; report the failure so the shell can retry.
            if engine.list_targets().is_ok() || engine_port_responding(s.remote_debugging_port) {
                return (
                    200,
                    "application/json",
                    serde_json::json!({
                        "ok": false,
                        "error": format!("cannot open tab in running engine: {create_err}"),
                    })
                    .to_string(),
                );
            }
            // Launch idle so the served shell opens the requested page itself
            // once the engine connects; launching with the URL would race with
            // that open and could leave two tabs for one address.
            match gecko.launch("about:blank", &s.profile_dir) {
                Ok(pid) => {
                    let id = state.open_tab(&url, "default");
                    state.record_visit(&url);
                    record_history(cfg, &url);
                    let _ = state.save(&cfg.state_path);
                    format!("launched engine (pid {pid}) for tab {id}: {url}")
                }
                Err(e) => {
                    let id = state.open_tab(&url, "default");
                    state.record_visit(&url);
                    record_history(cfg, &url);
                    let _ = state.save(&cfg.state_path);
                    format!("tab {id} recorded, engine not launched: {e}")
                }
            }
        }
    };
    (
        200,
        "application/json",
        serde_json::json!({"ok": true, "context": null, "message": msg, "url": url}).to_string(),
    )
}

fn engine_port_responding(port: u16) -> bool {
    use std::net::{SocketAddr, TcpStream};
    use std::time::Duration;
    TcpStream::connect_timeout(
        &SocketAddr::from(([127, 0, 0, 1], port)),
        Duration::from_millis(200),
    )
    .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    fn temp_cfg(name: &str) -> Config {
        let dir = std::env::temp_dir().join(format!("cross-server-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Config {
            shell_html: "<html></html>".to_string(),
            settings_path: dir.join("settings.toml"),
            state_path: dir.join("state.json"),
            port: 9223,
            rdp_port: 1,
            open_browser: false,
        }
    }

    fn call(cfg: &Config, method: &str, path: &str, body: &str) -> Value {
        let engine = EngineLink::new(cfg.rdp_port);
        call_with(cfg, &engine, method, path, body)
    }

    fn call_with(cfg: &Config, engine: &EngineLink, method: &str, path: &str, body: &str) -> Value {
        let window = HostWindow::new();
        let (status, _, payload) = route(
            method,
            path,
            body.as_bytes(),
            cfg,
            &cfg.shell_html,
            engine,
            &window,
        );
        assert_eq!(
            status, 200,
            "unexpected status for {method} {path}: {payload}"
        );
        serde_json::from_str(&payload).unwrap()
    }

    #[test]
    fn engine_port_probe_detects_listener() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(engine_port_responding(port));
        drop(listener);
        assert!(!engine_port_responding(port));
    }

    #[test]
    fn percent_decode_handles_query_escapes() {
        assert_eq!(percent_decode("rust+lang%20x%2Fy"), "rust lang x/y");
        assert_eq!(percent_decode("bad%zz%"), "bad%zz%");
    }

    #[test]
    fn history_endpoint_filters_and_deletes() {
        let cfg = temp_cfg("history");
        record_history(&cfg, "https://example.com/a");
        record_history(&cfg, "https://rust-lang.org");
        record_history(&cfg, "  ");

        let all = call(&cfg, "GET", "/api/history", "");
        assert_eq!(all["ok"], true);
        assert_eq!(all["count"], 2);

        let found = call(&cfg, "GET", "/api/history?q=rust%20lang", "");
        assert_eq!(found["count"], 0);
        let found = call(&cfg, "GET", "/api/history?q=rust+lang", "");
        assert_eq!(found["count"], 0);
        let rust = call(&cfg, "GET", "/api/history?q=rust&limit=1", "");
        assert_eq!(rust["count"], 1);
        assert_eq!(rust["entries"][0]["url"], "https://rust-lang.org");

        let id = rust["entries"][0]["id"].as_u64().unwrap();
        let removed = call(&cfg, "DELETE", &format!("/api/history?id={id}"), "");
        assert_eq!(removed["removed"], 1);
        let missing = call(&cfg, "DELETE", &format!("/api/history?id={id}"), "");
        assert_eq!(missing["ok"], false);

        let cleared = call(&cfg, "DELETE", "/api/history", "");
        assert_eq!(cleared["removed"], 1);
        assert_eq!(call(&cfg, "GET", "/api/history", "")["count"], 0);
        let _ = std::fs::remove_dir_all(cfg.settings_path.parent().unwrap());
    }

    #[test]
    fn bookmarks_endpoint_adds_updates_and_removes() {
        let cfg = temp_cfg("bookmarks");
        let added = call(
            &cfg,
            "POST",
            "/api/bookmarks",
            r#"{"action":"add","url":"https://example.com","title":"Example"}"#,
        );
        assert_eq!(added["ok"], true);
        let id = added["bookmark"]["id"].as_u64().unwrap();
        assert_eq!(added["bookmark"]["folder"], "Bookmarks");

        let updated = call(
            &cfg,
            "POST",
            "/api/bookmarks",
            &format!(r#"{{"action":"update","id":{id},"title":"New","folder":"Work"}}"#),
        );
        assert_eq!(updated["bookmark"]["title"], "New");
        assert_eq!(updated["bookmark"]["folder"], "Work");

        let list = call(&cfg, "GET", "/api/bookmarks", "");
        assert_eq!(list["count"], 1);
        assert_eq!(list["bookmarks"][0]["url"], "https://example.com");

        let removed = call(
            &cfg,
            "POST",
            "/api/bookmarks",
            &format!(r#"{{"action":"remove","id":{id}}}"#),
        );
        assert_eq!(removed["removed"], true);
        assert_eq!(call(&cfg, "GET", "/api/bookmarks", "")["count"], 0);
        let bad = call(&cfg, "POST", "/api/bookmarks", r#"{"action":"bogus"}"#);
        assert_eq!(bad["ok"], false);
        let _ = std::fs::remove_dir_all(cfg.settings_path.parent().unwrap());
    }

    #[test]
    fn downloads_endpoint_controls_status() {
        let cfg = temp_cfg("downloads");
        let added = call(
            &cfg,
            "POST",
            "/api/downloads",
            r#"{"action":"add","url":"https://example.com/files/a.pdf","total_bytes":100}"#,
        );
        assert_eq!(added["ok"], true);
        assert_eq!(added["download"]["filename"], "a.pdf");
        assert_eq!(added["download"]["status"], "in_progress");
        let id = added["download"]["id"].as_u64().unwrap();

        for (action, status) in [
            ("pause", "paused"),
            ("resume", "in_progress"),
            ("cancel", "cancelled"),
            ("complete", "completed"),
            ("fail", "failed"),
        ] {
            let res = call(
                &cfg,
                "POST",
                "/api/downloads",
                &format!(r#"{{"action":"{action}","id":{id}}}"#),
            );
            assert_eq!(res["ok"], true);
            assert_eq!(res["download"]["status"], status);
        }
        let list = call(&cfg, "GET", "/api/downloads", "");
        assert_eq!(list["count"], 1);
        let cleared = call(&cfg, "POST", "/api/downloads", r#"{"action":"clear"}"#);
        assert_eq!(cleared["removed"], 1);
        assert_eq!(call(&cfg, "GET", "/api/downloads", "")["count"], 0);
        let missing = call(
            &cfg,
            "POST",
            "/api/downloads",
            r#"{"action":"pause","id":999}"#,
        );
        assert_eq!(missing["ok"], false);
        let _ = std::fs::remove_dir_all(cfg.settings_path.parent().unwrap());
    }

    #[test]
    fn pin_and_mute_endpoints_toggle_flags() {
        let cfg = temp_cfg("flags");
        let pinned = call(&cfg, "POST", "/api/pin", r#"{"context":"ctx-1"}"#);
        assert_eq!(pinned["pinned"], true);
        let pinned = call(&cfg, "POST", "/api/pin", r#"{"context":"ctx-1"}"#);
        assert_eq!(pinned["pinned"], false);
        let pinned = call(
            &cfg,
            "POST",
            "/api/pin",
            r#"{"context":"ctx-1","pinned":true}"#,
        );
        assert_eq!(pinned["pinned"], true);
        let muted = call(&cfg, "POST", "/api/mute", r#"{"context":"ctx-1"}"#);
        assert_eq!(muted["muted"], true);

        let flags = TabFlags::load(&library_path(&cfg, "tab-flags.json"));
        assert!(flags.is_pinned("ctx-1"));
        assert!(flags.is_muted("ctx-1"));
        let missing = call(&cfg, "POST", "/api/mute", "{}");
        assert_eq!(missing["ok"], false);
        let _ = std::fs::remove_dir_all(cfg.settings_path.parent().unwrap());
    }

    #[test]
    fn bridge_endpoints_validate_context() {
        let cfg = temp_cfg("validate");
        assert_eq!(call(&cfg, "POST", "/api/find", "{}")["ok"], false);
        assert_eq!(call(&cfg, "POST", "/api/stop", "{}")["ok"], false);
        assert_eq!(call(&cfg, "POST", "/api/duplicate", "{}")["ok"], false);
        let _ = std::fs::remove_dir_all(cfg.settings_path.parent().unwrap());
    }

    #[test]
    fn guard_requires_json_on_delete_and_rejects_foreign_origin() {
        let req = Request {
            method: "DELETE".to_string(),
            path: "/api/history".to_string(),
            host: "127.0.0.1:9223".to_string(),
            origin: "http://127.0.0.1:9223".to_string(),
            content_type: "text/plain".to_string(),
            body: Vec::new(),
        };
        let (status, _, msg) = guard_request(&req, 9223).unwrap();
        assert_eq!(status, 415);
        assert!(msg.contains("Content-Type"));
        let mut json_delete = req;
        json_delete.content_type = "application/json".to_string();
        assert!(guard_request(&json_delete, 9223).is_none());
        json_delete.origin = "http://evil.example".to_string();
        assert_eq!(guard_request(&json_delete, 9223).unwrap().0, 403);
    }

    #[test]
    fn concurrent_bookmark_adds_do_not_overwrite_each_other() {
        let cfg = Arc::new(temp_cfg("concurrent"));
        let handles: Vec<_> = (0..8)
            .map(|i| {
                let cfg = Arc::clone(&cfg);
                std::thread::spawn(move || {
                    let body = format!(r#"{{"action":"add","url":"https://example.com/{i}"}}"#);
                    let res = call(&cfg, "POST", "/api/bookmarks", &body);
                    assert_eq!(res["ok"], true);
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap();
        }
        let list = call(&cfg, "GET", "/api/bookmarks", "");
        assert_eq!(list["count"], 8);
        let _ = std::fs::remove_dir_all(cfg.settings_path.parent().unwrap());
    }

    #[derive(Default)]
    struct MockState {
        tabs: Vec<(String, String, String)>,
        next_id: u32,
        emit_dialog: bool,
        fail_create: bool,
        files_calls: Vec<Value>,
        perm_calls: Vec<Value>,
    }

    fn mock_state(tabs: &[(&str, &str, &str)]) -> Arc<Mutex<MockState>> {
        Arc::new(Mutex::new(MockState {
            tabs: tabs
                .iter()
                .map(|(c, u, t)| (c.to_string(), u.to_string(), t.to_string()))
                .collect(),
            ..Default::default()
        }))
    }

    /// Minimal stateful BiDi remote agent for server-level bridge tests.
    fn start_mock_engine(state: Arc<Mutex<MockState>>) -> (u16, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut ws = tungstenite::accept(stream).unwrap();
            loop {
                let frame = match ws.read() {
                    Ok(f) => f,
                    Err(_) => break,
                };
                let tungstenite::Message::Text(text) = frame else {
                    break;
                };
                let req: Value = serde_json::from_str(text.as_str()).unwrap();
                let id = req["id"].as_u64().unwrap();
                let method = req["method"].as_str().unwrap();
                let params = &req["params"];
                let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                if method == "browsingContext.getTree" && st.emit_dialog {
                    st.emit_dialog = false;
                    let context = st
                        .tabs
                        .first()
                        .map(|t| t.0.clone())
                        .unwrap_or_else(|| "ctx-1".to_string());
                    let event = serde_json::json!({
                        "type": "event",
                        "method": "input.fileDialogOpened",
                        "params": {
                            "context": context,
                            "element": {"sharedId": "el-1"},
                            "multiple": false
                        }
                    });
                    ws.send(tungstenite::Message::Text(event.to_string().into()))
                        .unwrap();
                }
                let outcome: Result<Value, String> = match method {
                    "session.new" => Ok(serde_json::json!({"sessionId": "test"})),
                    "session.subscribe" => Ok(serde_json::json!({})),
                    "browsingContext.getTree" => {
                        let contexts: Vec<Value> = st
                            .tabs
                            .iter()
                            .map(|(ctx, url, _)| {
                                serde_json::json!({
                                    "context": ctx,
                                    "url": url,
                                    "originalOpener": null,
                                    "parent": null,
                                    "children": []
                                })
                            })
                            .collect();
                        Ok(serde_json::json!({"contexts": contexts}))
                    }
                    "script.evaluate" => {
                        let ctx = params["target"]["context"].as_str().unwrap_or("");
                        let title = st
                            .tabs
                            .iter()
                            .find(|t| t.0 == ctx)
                            .map(|t| t.2.clone())
                            .unwrap_or_default();
                        Ok(serde_json::json!({
                            "type": "success",
                            "result": {"type": "string", "value": title}
                        }))
                    }
                    "browsingContext.create" => {
                        if st.fail_create {
                            Err("cannot create tab".to_string())
                        } else {
                            st.next_id += 1;
                            let ctx = format!("ctx-new-{}", st.next_id);
                            st.tabs
                                .push((ctx.clone(), "about:blank".to_string(), String::new()));
                            Ok(serde_json::json!({"context": ctx}))
                        }
                    }
                    "browsingContext.navigate" => {
                        let ctx = params["context"].as_str().unwrap_or("");
                        let url = params["url"].as_str().unwrap_or("");
                        if let Some(tab) = st.tabs.iter_mut().find(|t| t.0 == ctx) {
                            tab.1 = url.to_string();
                        }
                        Ok(serde_json::json!({"navigation": "nav", "url": url}))
                    }
                    "browsingContext.close" => {
                        let ctx = params["context"].as_str().unwrap_or("");
                        st.tabs.retain(|t| t.0 != ctx);
                        Ok(serde_json::json!({}))
                    }
                    "input.setFiles" => {
                        st.files_calls.push(params.clone());
                        Ok(serde_json::json!({}))
                    }
                    "permissions.setPermission" => {
                        if params["descriptor"]["name"] == "bogus" {
                            Err("unknown permission".to_string())
                        } else {
                            st.perm_calls.push(params.clone());
                            Ok(serde_json::json!({}))
                        }
                    }
                    other => Err(format!("unexpected {other}")),
                };
                drop(st);
                let reply = match outcome {
                    Ok(result) => {
                        serde_json::json!({"type": "success", "id": id, "result": result})
                    }
                    Err(message) => {
                        serde_json::json!({"type": "error", "id": id, "message": message})
                    }
                };
                ws.send(tungstenite::Message::Text(reply.to_string().into()))
                    .unwrap();
            }
        });
        (port, handle)
    }

    #[test]
    fn suggest_endpoint_returns_query_ranked_matches_and_tail() {
        let cfg = temp_cfg("suggest");
        assert_eq!(
            call(
                &cfg,
                "POST",
                "/api/bookmarks",
                r#"{"action":"add","url":"https://rust-lang.org","title":"Rust"}"#
            )["ok"],
            true
        );
        assert_eq!(
            call(
                &cfg,
                "POST",
                "/api/bookmarks",
                r#"{"action":"add","url":"https://example.com/rust-guide","title":"Guide"}"#
            )["ok"],
            true
        );
        record_history(&cfg, "https://blog.example/rust");

        let empty = call(&cfg, "GET", "/api/suggest?q=%20", "");
        assert_eq!(empty["ok"], true);
        assert_eq!(empty["query"], "");
        assert_eq!(empty["suggestions"].as_array().unwrap().len(), 0);

        let one = call(&cfg, "GET", "/api/suggest?q=rust&limit=1", "");
        assert_eq!(one["query"], "rust");
        assert_eq!(one["suggestions"].as_array().unwrap().len(), 1);
        assert_eq!(one["suggestions"][0]["kind"], "bookmark");
        assert_eq!(one["suggestions"][0]["url"], "https://rust-lang.org");
        // limit=0 clamps to 1
        let clamped = call(&cfg, "GET", "/api/suggest?q=rust&limit=0", "");
        assert_eq!(clamped["suggestions"].as_array().unwrap().len(), 1);

        let all = call(&cfg, "GET", "/api/suggest?q=rust&limit=20", "");
        let items = all["suggestions"].as_array().unwrap();
        assert_eq!(items.len(), 4);
        assert_eq!(items[0]["url"], "https://rust-lang.org");
        assert_eq!(items[1]["url"], "https://example.com/rust-guide");
        assert_eq!(items[2]["kind"], "history");
        assert_eq!(items[3]["kind"], "search");
        assert_eq!(items[3]["url"], "https://search.brave.com/search?q=rust");

        let host = call(&cfg, "GET", "/api/suggest?q=example.com&limit=20", "");
        let host_items = host["suggestions"].as_array().unwrap();
        let tail = host_items.last().unwrap();
        assert_eq!(tail["kind"], "url");
        assert_eq!(tail["url"], "https://example.com");

        call(
            &cfg,
            "POST",
            "/api/settings",
            r#"{"search_template":"https://duckduckgo.com/?q={}"}"#,
        );
        let custom = call(&cfg, "GET", "/api/suggest?q=rust+lang&limit=20", "");
        let custom_items = custom["suggestions"].as_array().unwrap();
        let tail = custom_items.last().unwrap();
        assert_eq!(tail["kind"], "search");
        assert_eq!(tail["url"], "https://duckduckgo.com/?q=rust+lang");
        let _ = std::fs::remove_dir_all(cfg.settings_path.parent().unwrap());
    }

    #[test]
    fn session_endpoint_saves_restores_and_clears_with_mock_engine() {
        let cfg_dir = temp_cfg("session");
        let state = mock_state(&[
            ("ctx-1", "https://example.com/1", "One"),
            ("ctx-2", "https://example.com/2", "Two"),
            ("ctx-3", "about:blank", "New Tab"),
        ]);
        let (port, server) = start_mock_engine(Arc::clone(&state));
        let mut cfg = cfg_dir;
        cfg.rdp_port = port;
        let engine = EngineLink::new(port);

        let initial = call_with(&cfg, &engine, "GET", "/api/session", "");
        assert_eq!(initial["ok"], true);
        assert_eq!(initial["restore_session_on_start"], true);
        assert_eq!(initial["confirm_before_quit"], false);
        assert_eq!(initial["saved"]["count"], 0);
        assert_eq!(initial["saved"]["tabs"].as_array().unwrap().len(), 0);

        call_with(
            &cfg,
            &engine,
            "POST",
            "/api/settings",
            r#"{"restore_session_on_start":"false","confirm_before_quit":"true"}"#,
        );
        let flags = call_with(&cfg, &engine, "GET", "/api/session", "");
        assert_eq!(flags["restore_session_on_start"], false);
        assert_eq!(flags["confirm_before_quit"], true);

        let saved = call_with(
            &cfg,
            &engine,
            "POST",
            "/api/session",
            r#"{"action":"save"}"#,
        );
        assert_eq!(saved["ok"], true);
        assert_eq!(saved["saved"], 2);
        assert_eq!(saved["tabs"].as_array().unwrap().len(), 2);
        assert_eq!(saved["tabs"][0]["title"], "One");
        assert_eq!(saved["tabs"][1]["url"], "https://example.com/2");
        let on_disk = SessionStore::load(&library_path(&cfg, "session.json"));
        assert_eq!(on_disk.tabs.len(), 2);
        assert_eq!(
            call_with(&cfg, &engine, "GET", "/api/session", "")["saved"]["count"],
            2
        );

        let restored = call_with(
            &cfg,
            &engine,
            "POST",
            "/api/session",
            r#"{"action":"restore"}"#,
        );
        assert_eq!(restored["ok"], true);
        assert_eq!(restored["count"], 2);
        assert_eq!(restored["failed"].as_array().unwrap().len(), 0);
        assert_eq!(restored["restored"][0]["context"], "ctx-new-1");
        assert_eq!(restored["restored"][0]["title"], "One");
        assert_eq!(restored["restored"][0]["url"], "https://example.com/1");
        assert_eq!(restored["restored"][1]["context"], "ctx-new-2");
        assert_eq!(
            SessionStore::load(&library_path(&cfg, "session.json"))
                .tabs
                .len(),
            0
        );
        assert_eq!(state.lock().unwrap().tabs.len(), 5);

        // A failed entry stays in the snapshot; successful ones are reported.
        let path = library_path(&cfg, "session.json");
        (SessionStore {
            tabs: vec![
                SessionTab {
                    title: "Good".into(),
                    url: "https://ok.example".into(),
                },
                SessionTab {
                    title: "Bad".into(),
                    url: "".into(),
                },
            ],
        })
        .save(&path)
        .unwrap();
        let partial = call_with(
            &cfg,
            &engine,
            "POST",
            "/api/session",
            r#"{"action":"restore"}"#,
        );
        assert_eq!(partial["ok"], false);
        assert_eq!(partial["count"], 1);
        assert_eq!(partial["restored"][0]["url"], "https://ok.example");
        assert_eq!(partial["failed"][0]["url"], "");
        assert!(partial["error"].is_string());
        let remaining = SessionStore::load(&path);
        assert_eq!(remaining.tabs.len(), 1);
        assert_eq!(remaining.tabs[0].title, "Bad");

        let cleared = call_with(
            &cfg,
            &engine,
            "POST",
            "/api/session",
            r#"{"action":"clear"}"#,
        );
        assert_eq!(cleared["ok"], true);
        assert_eq!(cleared["cleared"], true);
        assert_eq!(
            call_with(&cfg, &engine, "GET", "/api/session", "")["saved"]["count"],
            0
        );
        let bad = call_with(
            &cfg,
            &engine,
            "POST",
            "/api/session",
            r#"{"action":"bogus"}"#,
        );
        assert_eq!(bad["ok"], false);

        drop(engine);
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(cfg.settings_path.parent().unwrap());
    }

    #[test]
    fn suspend_endpoint_suspends_merges_and_resumes_with_mock_engine() {
        let state = mock_state(&[
            ("ctx-1", "https://a.example", "A"),
            ("ctx-2", "https://b.example", "B"),
            ("ctx-3", "https://a.example", "A again"),
        ]);
        let (port, server) = start_mock_engine(Arc::clone(&state));
        let mut cfg = temp_cfg("suspend");
        cfg.rdp_port = port;
        let engine = EngineLink::new(port);

        let initial = call_with(&cfg, &engine, "GET", "/api/suspend", "");
        assert_eq!(initial["ok"], true);
        assert_eq!(initial["count"], 0);
        assert_eq!(initial["workspaces"].as_array().unwrap().len(), 0);

        let partial = call_with(
            &cfg,
            &engine,
            "POST",
            "/api/suspend",
            r#"{"action":"suspend","workspace":"work","contexts":["ctx-1","ctx-2","missing"]}"#,
        );
        assert_eq!(partial["ok"], false);
        assert_eq!(partial["workspace"], "work");
        assert_eq!(partial["count"], 2);
        assert_eq!(partial["suspended"].as_array().unwrap().len(), 2);
        assert_eq!(partial["suspended"][0]["title"], "A");
        assert_eq!(partial["suspended"][1]["url"], "https://b.example");
        assert_eq!(partial["failed"][0]["context"], "missing");
        assert!(partial["error"].is_string());
        assert_eq!(state.lock().unwrap().tabs.len(), 1);

        // Same URL merges without duplicating.
        let merged = call_with(
            &cfg,
            &engine,
            "POST",
            "/api/suspend",
            r#"{"action":"suspend","workspace":"work","contexts":["ctx-3"]}"#,
        );
        assert_eq!(merged["ok"], true);
        assert_eq!(merged["count"], 2);
        assert_eq!(merged["failed"].as_array().unwrap().len(), 0);
        assert_eq!(state.lock().unwrap().tabs.len(), 0);

        let listed = call_with(&cfg, &engine, "GET", "/api/suspend", "");
        assert_eq!(listed["count"], 1);
        assert_eq!(listed["workspaces"][0]["workspace"], "work");
        assert_eq!(listed["workspaces"][0]["count"], 2);
        assert_eq!(listed["workspaces"][0]["tabs"].as_array().unwrap().len(), 2);

        // Failed reopens stay suspended; successful ones are removed.
        state.lock().unwrap().fail_create = true;
        let failed = call_with(
            &cfg,
            &engine,
            "POST",
            "/api/suspend",
            r#"{"action":"resume","workspace":"work"}"#,
        );
        assert_eq!(failed["ok"], false);
        assert_eq!(failed["count"], 0);
        assert_eq!(failed["failed"].as_array().unwrap().len(), 2);
        assert_eq!(failed["failed"][0]["url"], "https://a.example");
        assert!(failed["error"].is_string());
        let still = call_with(&cfg, &engine, "GET", "/api/suspend", "");
        assert_eq!(still["count"], 1);
        assert_eq!(still["workspaces"][0]["tabs"].as_array().unwrap().len(), 2);

        state.lock().unwrap().fail_create = false;
        let resumed = call_with(
            &cfg,
            &engine,
            "POST",
            "/api/suspend",
            r#"{"action":"resume","workspace":"work"}"#,
        );
        assert_eq!(resumed["ok"], true);
        assert_eq!(resumed["workspace"], "work");
        assert_eq!(resumed["count"], 2);
        assert_eq!(resumed["restored"][0]["context"], "ctx-new-1");
        assert_eq!(resumed["restored"][0]["title"], "A");
        assert_eq!(resumed["restored"][1]["url"], "https://b.example");
        assert_eq!(resumed["failed"].as_array().unwrap().len(), 0);
        assert_eq!(
            call_with(&cfg, &engine, "GET", "/api/suspend", "")["count"],
            0
        );

        let missing = call_with(
            &cfg,
            &engine,
            "POST",
            "/api/suspend",
            r#"{"action":"resume","workspace":"work"}"#,
        );
        assert_eq!(missing["ok"], false);
        assert_eq!(
            call_with(
                &cfg,
                &engine,
                "POST",
                "/api/suspend",
                r#"{"action":"suspend","workspace":"work","contexts":[]}"#
            )["ok"],
            false
        );
        assert_eq!(
            call_with(
                &cfg,
                &engine,
                "POST",
                "/api/suspend",
                r#"{"action":"bogus","workspace":"work"}"#
            )["ok"],
            false
        );

        drop(engine);
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(cfg.settings_path.parent().unwrap());
    }

    #[test]
    fn file_picker_endpoint_accepts_and_dismisses_dialogs_with_mock_engine() {
        let state = mock_state(&[("ctx-1", "https://example.com", "Example")]);
        let (port, server) = start_mock_engine(Arc::clone(&state));
        let mut cfg = temp_cfg("file-picker");
        cfg.rdp_port = port;
        let engine = EngineLink::new(port);

        state.lock().unwrap().emit_dialog = true;
        let listed = call_with(&cfg, &engine, "GET", "/api/file-picker", "");
        assert_eq!(listed["ok"], true);
        assert_eq!(listed["count"], 1);
        assert_eq!(listed["dialogs"][0]["id"], "fd-1");
        assert_eq!(listed["dialogs"][0]["context"], "ctx-1");
        assert_eq!(listed["dialogs"][0]["multiple"], false);

        assert_eq!(
            call_with(
                &cfg,
                &engine,
                "POST",
                "/api/file-picker",
                r#"{"action":"accept","id":"fd-1","files":[]}"#
            )["ok"],
            false
        );
        assert_eq!(
            call_with(
                &cfg,
                &engine,
                "POST",
                "/api/file-picker",
                r#"{"action":"accept","id":"fd-1","files":["ok.txt",5]}"#
            )["ok"],
            false
        );
        assert_eq!(
            call_with(
                &cfg,
                &engine,
                "POST",
                "/api/file-picker",
                r#"{"action":"accept","id":"fd-404","files":["ok.txt"]}"#
            )["ok"],
            false
        );

        let accepted = call_with(
            &cfg,
            &engine,
            "POST",
            "/api/file-picker",
            r#"{"action":"accept","id":"fd-1","files":["C:\\tmp\\a.txt"]}"#,
        );
        assert_eq!(accepted["ok"], true);
        assert_eq!(accepted["accepted"], true);
        assert_eq!(accepted["id"], "fd-1");
        assert_eq!(accepted["context"], "ctx-1");
        assert_eq!(accepted["files"][0], r"C:\tmp\a.txt");
        {
            let st = state.lock().unwrap();
            assert_eq!(st.files_calls.len(), 1);
            assert_eq!(st.files_calls[0]["context"], "ctx-1");
            assert_eq!(st.files_calls[0]["element"]["sharedId"], "el-1");
            assert_eq!(st.files_calls[0]["files"][0], r"C:\tmp\a.txt");
        }
        assert_eq!(
            call_with(&cfg, &engine, "GET", "/api/file-picker", "")["count"],
            0
        );

        state.lock().unwrap().emit_dialog = true;
        let listed = call_with(&cfg, &engine, "GET", "/api/file-picker", "");
        assert_eq!(listed["count"], 1);
        assert_eq!(listed["dialogs"][0]["id"], "fd-2");
        let dismissed = call_with(
            &cfg,
            &engine,
            "POST",
            "/api/file-picker",
            r#"{"action":"dismiss","id":"fd-2"}"#,
        );
        assert_eq!(dismissed["ok"], true);
        assert_eq!(
            call_with(
                &cfg,
                &engine,
                "POST",
                "/api/file-picker",
                r#"{"action":"dismiss","id":"fd-2"}"#
            )["ok"],
            false
        );
        assert_eq!(
            call_with(&cfg, &engine, "GET", "/api/file-picker", "")["count"],
            0
        );

        drop(engine);
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(cfg.settings_path.parent().unwrap());
    }

    #[test]
    fn permission_endpoint_sets_lists_and_removes_rules_with_mock_engine() {
        let state = mock_state(&[]);
        let (port, server) = start_mock_engine(Arc::clone(&state));
        let mut cfg = temp_cfg("permission");
        cfg.rdp_port = port;
        let engine = EngineLink::new(port);

        let initial = call_with(&cfg, &engine, "GET", "/api/permission", "");
        assert_eq!(initial["ok"], true);
        assert_eq!(initial["count"], 0);
        assert_eq!(initial["rules"].as_array().unwrap().len(), 0);

        for bad in [
            r#"{"action":"bogus","origin":"https://example.com","permission":"geolocation","state":"granted"}"#,
            r#"{"action":"set","origin":"not-an-origin","permission":"geolocation","state":"granted"}"#,
            r#"{"action":"set","origin":"https://example.com","permission":"","state":"granted"}"#,
            r#"{"action":"set","origin":"https://example.com","permission":"geolocation","state":"maybe"}"#,
        ] {
            let res = call_with(&cfg, &engine, "POST", "/api/permission", bad);
            assert_eq!(res["ok"], false, "expected rejection for {bad}");
            assert!(res["error"].is_string());
        }
        assert_eq!(state.lock().unwrap().perm_calls.len(), 0);

        let granted = call_with(
            &cfg,
            &engine,
            "POST",
            "/api/permission",
            r#"{"action":"set","origin":"https://example.com","permission":"geolocation","state":"granted"}"#,
        );
        assert_eq!(granted["ok"], true);
        assert_eq!(granted["rule"]["origin"], "https://example.com");
        assert_eq!(granted["rule"]["permission"], "geolocation");
        assert_eq!(granted["rule"]["state"], "granted");

        let denied = call_with(
            &cfg,
            &engine,
            "POST",
            "/api/permission",
            r#"{"action":"set","origin":"https://example.com","permission":"notifications","state":"denied"}"#,
        );
        assert_eq!(denied["ok"], true);
        {
            let st = state.lock().unwrap();
            assert_eq!(st.perm_calls.len(), 2);
            assert_eq!(st.perm_calls[0]["descriptor"]["name"], "geolocation");
            assert_eq!(st.perm_calls[0]["state"], "granted");
            assert_eq!(st.perm_calls[0]["origin"], "https://example.com");
            assert_eq!(st.perm_calls[1]["descriptor"]["name"], "notifications");
            assert_eq!(st.perm_calls[1]["state"], "denied");
        }

        let listed = call_with(&cfg, &engine, "GET", "/api/permission", "");
        assert_eq!(listed["count"], 2);
        assert_eq!(listed["rules"][0]["permission"], "geolocation");
        assert_eq!(listed["rules"][1]["permission"], "notifications");
        assert_eq!(listed["rules"][1]["state"], "denied");

        // Prompt removes the stored rule and is passed through to the engine.
        let prompt = call_with(
            &cfg,
            &engine,
            "POST",
            "/api/permission",
            r#"{"action":"set","origin":"https://example.com","permission":"geolocation","state":"prompt"}"#,
        );
        assert_eq!(prompt["ok"], true);
        assert_eq!(prompt["rule"]["state"], "prompt");
        assert_eq!(
            state.lock().unwrap().perm_calls.last().unwrap()["state"],
            "prompt"
        );
        let listed = call_with(&cfg, &engine, "GET", "/api/permission", "");
        assert_eq!(listed["count"], 1);
        assert_eq!(listed["rules"][0]["permission"], "notifications");

        // Invalid descriptor from the engine fails without touching the store.
        let bogus = call_with(
            &cfg,
            &engine,
            "POST",
            "/api/permission",
            r#"{"action":"set","origin":"https://example.com","permission":"bogus","state":"granted"}"#,
        );
        assert_eq!(bogus["ok"], false);
        assert!(bogus["error"]
            .as_str()
            .unwrap()
            .contains("cannot set permission"));
        let listed = call_with(&cfg, &engine, "GET", "/api/permission", "");
        assert_eq!(listed["count"], 1);
        assert_eq!(listed["rules"][0]["permission"], "notifications");

        drop(engine);
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(cfg.settings_path.parent().unwrap());
    }

    #[test]
    fn open_start_tabs_reuses_startup_tab_and_drops_extras() {
        let state = mock_state(&[
            ("ctx-1", "about:blank", ""),
            ("ctx-extra", "about:blank", "New Tab"),
        ]);
        let (port, server) = start_mock_engine(Arc::clone(&state));
        let handle = ServerHandle {
            url: String::new(),
            stop: Arc::new(AtomicBool::new(false)),
            engine: Arc::new(EngineLink::new(port)),
            window: Arc::new(HostWindow::new()),
        };
        let urls = vec![
            "https://one.example/".to_string(),
            "https://two.example/".to_string(),
        ];
        handle.open_start_tabs(&urls).unwrap();
        let tabs = state.lock().unwrap().tabs.clone();
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs[0].0, "ctx-1");
        assert_eq!(tabs[0].1, "https://one.example/");
        assert_eq!(tabs[1].0, "ctx-new-1");
        assert_eq!(tabs[1].1, "https://two.example/");
        drop(handle);
        server.join().unwrap();
    }

    #[test]
    fn permission_failure_keeps_local_store_unchanged() {
        let mut cfg = temp_cfg("permission-offline");
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        cfg.rdp_port = listener.local_addr().unwrap().port();
        drop(listener);
        let path = library_path(&cfg, "permissions.json");
        let mut perms = Permissions::default();
        perms
            .set("https://example.com", "notifications", "denied")
            .unwrap();
        perms.save(&path).unwrap();

        let res = call(
            &cfg,
            "POST",
            "/api/permission",
            r#"{"action":"set","origin":"https://example.com","permission":"camera","state":"granted"}"#,
        );
        assert_eq!(res["ok"], false);
        assert!(res["error"]
            .as_str()
            .unwrap()
            .contains("cannot set permission"));
        let after = call(&cfg, "GET", "/api/permission", "");
        assert_eq!(after["count"], 1);
        assert_eq!(after["rules"][0]["permission"], "notifications");
        let _ = std::fs::remove_dir_all(cfg.settings_path.parent().unwrap());
    }
}
