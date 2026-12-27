use crate::engine::{Engine, EngineLink, GeckoEngine};
use crate::features::{classify, search_url, BrowserState, UrlbarTarget};
use crate::settings::Settings;
use crate::window::HostWindow;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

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

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
    pub fn close_engine(&self) {
        let _ = self.engine.close_browser();
    }
    /// Navigate the engine's startup blank tab to `url` and close any extra
    /// startup contexts, leaving exactly one clean engine tab.
    pub fn open_initial_tab(&self, url: &str) -> Result<(), String> {
        let targets = self.engine.list_targets()?;
        let Some(first) = targets.first() else {
            self.engine.create_tab(Some(url))?;
            return Ok(());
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
        Ok(())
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
    if req.method == "POST" && !is_json(&req.content_type) {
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
        ("GET", "/api/tabs") => (200, "application/json", tabs_json(engine)),
        ("GET", "/api/view") => (200, "application/json", view_json(query, engine)),
        ("POST", "/api/open") => open_json(body, cfg, engine),
        ("POST", "/api/navigate") => (200, "application/json", navigate_json(body, engine)),
        ("POST", "/api/input") => (200, "application/json", input_json(body, engine)),
        ("POST", "/api/close") => (200, "application/json", close_json(body, engine)),
        ("POST", "/api/window") => (200, "application/json", window_json(body, window)),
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

fn tabs_json(engine: &EngineLink) -> String {
    match engine.list_targets() {
        Ok(targets) => {
            let tabs: Vec<serde_json::Value> = targets
                .iter()
                .map(|t| {
                    serde_json::json!({
                        "id": t.id,
                        "title": t.title,
                        "url": t.url,
                        "type": t.r#type,
                        "opener": t.opener,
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
        })
        .to_string(),
        Err(e) => serde_json::json!({"ok": false, "error": e}).to_string(),
    }
}

fn navigate_json(body: &[u8], engine: &EngineLink) -> String {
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
            engine.navigate(context, url).map(|_| ())
        }
        other => Err(format!("unknown navigation action '{other}'")),
    };
    match result {
        Ok(()) => serde_json::json!({"ok": true}).to_string(),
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

fn close_json(body: &[u8], engine: &EngineLink) -> String {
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
        Ok(()) => serde_json::json!({"ok": true}).to_string(),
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
                    let _ = state.save(&cfg.state_path);
                    format!("launched engine (pid {pid}) for tab {id}: {url}")
                }
                Err(e) => {
                    let id = state.open_tab(&url, "default");
                    state.record_visit(&url);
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

fn err_json(msg: &str) -> String {
    serde_json::json!({ "error": msg }).to_string()
}

#[cfg(test)]
mod tests {
    use super::engine_port_responding;
    use std::net::TcpListener;

    #[test]
    fn engine_port_probe_detects_listener() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(engine_port_responding(port));
        drop(listener);
        assert!(!engine_port_responding(port));
    }
}
