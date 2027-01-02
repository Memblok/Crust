//! cross - a Rust browser shell hosted in an installed Gecko browser.
//! Pages render in a headless Gecko engine; the shell runs in a chrome-hidden Gecko window.

// Release builds use the Windows GUI subsystem so double-clicking cross.exe does
// not flash a console window. CLI invocations attach to the parent console.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod engine;
mod features;
mod library;
mod privacy;
mod server;
mod settings;
mod shortcut;
mod window;

use engine::{BiDiClient, Engine, GeckoEngine};
use features::{resolve_input, BrowserState, Workspaces};
use settings::Settings;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const EMBEDDED_SHELL: &str = include_str!("../cross-shell.html");

const HOST_USER_CHROME: &str = r#"
#navigator-toolbox, #TabsToolbar, #nav-bar, #PersonalToolbar, #sidebar-box, #sidebar-main, #sidebar-splitter, #browser-bottombox { display: none !important; }
#browser, #appcontent, #tabbrowser-tabbox, #tabbrowser-tabpanels { padding: 0 !important; margin: 0 !important; }
"#;

const HOST_USER_JS: &str = r#"
user_pref("toolkit.legacyUserProfileCustomizations.stylesheets", true);
user_pref("browser.shell.checkDefaultBrowser", false);
user_pref("browser.aboutwelcome.enabled", false);
user_pref("browser.aboutwelcome.skipped", true);
user_pref("datareporting.policy.dataSubmissionEnabled", false);
user_pref("app.normandy.enabled", false);
user_pref("browser.startup.page", 0);
user_pref("browser.sessionstore.resume_from_crash", false);
user_pref("browser.tabs.warnOnClose", false);
"#;

fn data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("cross")
}

fn settings_path() -> PathBuf {
    data_dir().join("settings.toml")
}

fn state_path() -> PathBuf {
    data_dir().join("state.json")
}

fn workspaces_path() -> PathBuf {
    data_dir().join("workspaces.json")
}

#[cfg(all(windows, not(debug_assertions)))]
fn attach_parent_console() {
    use std::ffi::c_void;
    type Handle = *mut c_void;
    const STD_INPUT_HANDLE: u32 = -10i32 as u32;
    const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
    const STD_ERROR_HANDLE: u32 = -12i32 as u32;
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;

    #[link(name = "kernel32")]
    extern "system" {
        fn AttachConsole(process_id: u32) -> i32;
        fn GetStdHandle(std_handle: u32) -> Handle;
        fn SetStdHandle(std_handle: u32, handle: Handle) -> i32;
        fn CreateFileW(
            name: *const u16,
            access: u32,
            share: u32,
            security: *mut c_void,
            disposition: u32,
            flags: u32,
            template: Handle,
        ) -> Handle;
    }

    unsafe fn open_console(name: &str, access: u32) -> Handle {
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        CreateFileW(
            wide.as_ptr(),
            access,
            3, // FILE_SHARE_READ | FILE_SHARE_WRITE
            std::ptr::null_mut(),
            3, // OPEN_EXISTING
            0,
            std::ptr::null_mut(),
        )
    }

    unsafe {
        let out = GetStdHandle(STD_OUTPUT_HANDLE);
        // Redirected/piped output already has a valid handle; keep it.
        if !out.is_null() && out as isize != -1 {
            return;
        }
        if AttachConsole(ATTACH_PARENT_PROCESS) == 0 {
            return;
        }
        let out_handle = open_console("CONOUT$", 0x4000_0000); // GENERIC_WRITE
        if !out_handle.is_null() && out_handle as isize != -1 {
            SetStdHandle(STD_OUTPUT_HANDLE, out_handle);
            SetStdHandle(STD_ERROR_HANDLE, out_handle);
        }
        let in_handle = open_console("CONIN$", 0x8000_0000); // GENERIC_READ
        if !in_handle.is_null() && in_handle as isize != -1 {
            SetStdHandle(STD_INPUT_HANDLE, in_handle);
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Double-click / no args: open the Gecko-hosted cross shell.
    if args.is_empty() {
        return match gui_cmd(&[]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("cross: {err}");
                ExitCode::FAILURE
            }
        };
    }
    #[cfg(all(windows, not(debug_assertions)))]
    unsafe {
        attach_parent_console();
    }
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("cross: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let (cmd, rest) = args.split_first().ok_or(USAGE)?;
    match cmd.as_str() {
        "settings" => settings_cmd(rest),
        "open" => open_cmd(rest),
        "tab" => tab_cmd(rest),
        "workspace" => workspace_cmd(rest),
        "session" => session_cmd(rest),
        "serve" => serve_cmd(rest),
        "gui" => gui_cmd(rest),
        "shortcut" => shortcut_cmd(rest),
        "help" | "--help" | "-h" => {
            println!("{USAGE}");
            Ok(())
        }
        other => Err(format!("unknown command '{other}'\n{USAGE}")),
    }
}

const USAGE: &str = "usage:
  cross
  cross gui [--url <url or search>]
  cross shortcut
  cross serve [--shell <path>] [--port <n>]
  cross settings show
  cross settings get <key>
  cross settings set <key> <value>
  cross open <url or search text>
  cross tab list
  cross tab new <url> [workspace]
  cross tab close <id>
  cross tab switch <id>
  cross workspace list
  cross workspace new <name>
  cross session save
  cross session load";

fn settings_cmd(args: &[String]) -> Result<(), String> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let path = settings_path();
    let mut s = Settings::load(&path);
    match args.as_slice() {
        ["show"] => {
            print!(
                "{}",
                toml::to_string_pretty(&s).expect("settings serializes")
            );
            Ok(())
        }
        ["get", key] => s
            .get(key)
            .map(|v| println!("{v}"))
            .ok_or_else(|| format!("unknown setting '{key}'")),
        ["set", key, value] => {
            s.set(key, value)?;
            s.save(&path)
                .map_err(|e| format!("cannot write {path:?}: {e}"))?;
            println!("{key} = {value}");
            Ok(())
        }
        _ => Err(format!("bad settings arguments\n{USAGE}")),
    }
}

fn open_cmd(args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        return Err(format!("missing url or search text\n{USAGE}"));
    }
    let input = args.join(" ");
    let s = Settings::load(&settings_path());
    let url = resolve_input(&input, &s).ok_or("missing url or search text")?;

    let mut state = BrowserState::load(&state_path());
    let id = state.open_tab(&url, "default");
    state.record_visit(&url);
    state.save(&state_path()).map_err(|e| e.to_string())?;
    println!("opening tab {id} in cross: {url}");
    launch_gui(StartTarget::One(url))
}

/// Local session bookkeeping only. Live tabs belong to the running Gecko engine.
fn tab_cmd(args: &[String]) -> Result<(), String> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut state = BrowserState::load(&state_path());
    match args.as_slice() {
        ["list"] => {
            if state.tabs.is_empty() {
                println!("no recorded tabs");
                return Ok(());
            }
            for t in &state.tabs {
                let marker = if state.active_tab == Some(t.id) {
                    "*"
                } else {
                    " "
                };
                let pin = if t.pinned { " [pinned]" } else { "" };
                println!("{marker} {:>3}  {:<12} {}{pin}", t.id, t.workspace, t.url);
            }
            Ok(())
        }
        ["new", url, rest @ ..] => {
            let ws = rest.first().copied().unwrap_or("default");
            let mut workspaces: Workspaces = load_workspaces();
            workspaces.ensure(ws);
            save_workspaces(&workspaces)?;
            let id = state.open_tab(url, ws);
            state.save(&state_path()).map_err(|e| e.to_string())?;
            println!("recorded tab {id} in workspace '{ws}' (open it in the browser with: cross open {url})");
            Ok(())
        }
        ["close", raw] => {
            let id: u64 = raw
                .parse()
                .map_err(|_| format!("'{raw}' is not a tab id"))?;
            if !state.close_tab(id) {
                return Err(format!("no tab {id}"));
            }
            state.save(&state_path()).map_err(|e| e.to_string())?;
            println!("removed recorded tab {id}");
            Ok(())
        }
        ["switch", raw] => {
            let id: u64 = raw
                .parse()
                .map_err(|_| format!("'{raw}' is not a tab id"))?;
            if !state.switch_tab(id) {
                return Err(format!("no tab {id}"));
            }
            state.save(&state_path()).map_err(|e| e.to_string())?;
            println!("active recorded tab {id}");
            Ok(())
        }
        _ => Err(format!("bad tab arguments\n{USAGE}")),
    }
}

fn workspace_cmd(args: &[String]) -> Result<(), String> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut workspaces = load_workspaces();
    match args.as_slice() {
        ["list"] => {
            let state = BrowserState::load(&state_path());
            let map = workspaces.tabs_by_workspace(&state);
            for (name, tabs) in map {
                println!("{name}: {} tab(s)", tabs.len());
            }
            Ok(())
        }
        ["new", name] => {
            workspaces.ensure(name);
            save_workspaces(&workspaces)?;
            println!("workspace '{name}' ready");
            Ok(())
        }
        _ => Err(format!("bad workspace arguments\n{USAGE}")),
    }
}

fn session_cmd(args: &[String]) -> Result<(), String> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let state = BrowserState::load(&state_path());
    match args.as_slice() {
        ["save"] => {
            state.save(&state_path()).map_err(|e| e.to_string())?;
            println!(
                "saved {} tab(s) to {}",
                state.tabs.len(),
                state_path().display()
            );
            Ok(())
        }
        ["load"] => {
            let loaded = BrowserState::load(&state_path());
            println!(
                "restored {} tab(s), active {:?}",
                loaded.tabs.len(),
                loaded.active_tab
            );
            Ok(())
        }
        _ => Err(format!("bad session arguments\n{USAGE}")),
    }
}

/// Dev server: serves the shell HTML and bridges it to the Gecko remote agent.
fn serve_cmd(args: &[String]) -> Result<(), String> {
    let mut shell: Option<PathBuf> = None;
    let mut port: u16 = 9223;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--shell" => {
                i += 1;
                let p = args.get(i).ok_or("missing path after --shell")?;
                shell = Some(PathBuf::from(p));
            }
            "--port" => {
                i += 1;
                let p = args.get(i).ok_or("missing number after --port")?;
                port = p
                    .parse()
                    .map_err(|_| format!("'{p}' is not a port number"))?;
            }
            other => return Err(format!("unknown serve argument '{other}'")),
        }
        i += 1;
    }
    let shell_html = match shell {
        Some(path) => std::fs::read_to_string(&path)
            .map_err(|e| format!("cannot read shell {}: {e}", path.display()))?,
        None => EMBEDDED_SHELL.to_string(),
    };
    let settings = Settings::load(&settings_path());
    server::serve(server::Config {
        shell_html,
        settings_path: settings_path(),
        state_path: state_path(),
        port,
        rdp_port: settings.remote_debugging_port,
        open_browser: true,
    })
}

fn gui_cmd(args: &[String]) -> Result<(), String> {
    let mut initial: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--url" => {
                i += 1;
                let text = args.get(i).ok_or("missing url after --url")?;
                initial = Some(text.clone());
            }
            other => return Err(format!("unknown gui argument '{other}'\n{USAGE}")),
        }
        i += 1;
    }
    let s = Settings::load(&settings_path());
    let start = start_target(initial, &s, &data_dir().join("session.json"))?;
    launch_gui(start)
}

#[derive(Debug, PartialEq)]
enum StartTarget {
    One(String),
    Restore(Vec<String>),
}

/// Pick what the GUI opens on start: explicit --url only, else the saved
/// session tabs when enabled, else home_url (or about:blank).
fn start_target(
    initial: Option<String>,
    settings: &Settings,
    session_path: &Path,
) -> Result<StartTarget, String> {
    match initial {
        Some(text) => Ok(StartTarget::One(
            resolve_input(&text, settings).ok_or("missing url after --url")?,
        )),
        None => {
            let restored: Vec<String> = if settings.restore_session_on_start {
                library::SessionStore::load(session_path)
                    .tabs
                    .into_iter()
                    .map(|tab| tab.url.trim().to_string())
                    .filter(|url| !url.is_empty())
                    .collect()
            } else {
                Vec::new()
            };
            if restored.is_empty() {
                let home = if settings.home_url.trim().is_empty() {
                    "about:blank".to_string()
                } else {
                    settings.home_url.clone()
                };
                Ok(StartTarget::One(home))
            } else {
                Ok(StartTarget::Restore(restored))
            }
        }
    }
}

fn resolve_gecko_binary(settings: &Settings) -> Result<PathBuf, String> {
    let configured = &settings.engine_path;
    if !configured.as_os_str().is_empty() {
        if configured
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("zen.exe"))
        {
            return Err(
                "engine_path points to Zen. cross uses plain Gecko (Mozilla Firefox); set engine_path to firefox.exe."
                    .to_string(),
            );
        }
        if configured.is_file() {
            return Ok(configured.clone());
        }
        return Err(format!(
            "engine_path '{}' was not found. Set a valid Gecko binary with: cross settings set engine_path \"C:\\Program Files\\Mozilla Firefox\\firefox.exe\"",
            configured.display()
        ));
    }
    // Prefer system environment overrides and installed Firefox.
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(path) = std::env::var_os("CROSS_GECKO_BIN") {
        candidates.push(PathBuf::from(path));
    }
    // Installed plain Firefox is the engine for Cross.
    if let Some(dir) = std::env::var_os("ProgramFiles") {
        candidates.push(
            PathBuf::from(dir)
                .join("Mozilla Firefox")
                .join("firefox.exe"),
        );
    }
    if let Some(dir) = std::env::var_os("ProgramFiles(x86)") {
        candidates.push(
            PathBuf::from(dir)
                .join("Mozilla Firefox")
                .join("firefox.exe"),
        );
    }
    if let Some(dir) = std::env::var_os("LOCALAPPDATA") {
        candidates.push(
            PathBuf::from(&dir)
                .join("Mozilla Firefox")
                .join("firefox.exe"),
        );
        candidates.push(
            PathBuf::from(&dir)
                .join("Programs")
                .join("Mozilla Firefox")
                .join("firefox.exe"),
        );
        candidates.push(
            PathBuf::from(&dir)
                .join("Programs")
                .join("Mozilla Firefox")
                .join("core")
                .join("firefox.exe"),
        );
    }
    candidates.into_iter().find(|p| p.is_file()).ok_or_else(|| {
        "Gecko engine was not found. Set engine_path with: cross settings set engine_path \"C:\\Program Files\\Mozilla Firefox\\firefox.exe\"".to_string()
    })
}

fn prepare_host_profile(dir: &Path) -> Result<(), String> {
    let chrome = dir.join("chrome");
    std::fs::create_dir_all(&chrome)
        .map_err(|e| format!("cannot create shell profile {}: {e}", chrome.display()))?;
    engine::clear_session_restore(dir)
        .map_err(|e| format!("cannot clear shell profile session: {e}"))?;
    // A fresh Gecko profile ignores the stylesheet pref from user.js on first start.
    privacy::write_profile_files(dir, HOST_USER_JS)
        .map_err(|e| format!("cannot write shell profile prefs: {e}"))?;
    std::fs::write(chrome.join("userChrome.css"), HOST_USER_CHROME)
        .map_err(|e| format!("cannot write shell profile userChrome.css: {e}"))?;
    Ok(())
}

fn free_port() -> Result<u16, String> {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .map_err(|e| format!("cannot reserve local port: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    drop(listener);
    Ok(port)
}

fn port_in_use(port: u16) -> bool {
    TcpStream::connect_timeout(
        &SocketAddr::from(([127, 0, 0, 1], port)),
        Duration::from_millis(200),
    )
    .is_ok()
}

fn wait_for_port(port: u16, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if port_in_use(port) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

fn connect_bidi(port: u16, timeout: Duration) -> Result<BiDiClient, String> {
    let deadline = Instant::now() + timeout;
    let mut last = String::new();
    while Instant::now() < deadline {
        match BiDiClient::connect(port) {
            Ok(client) => return Ok(client),
            Err(e) => {
                last = e;
                std::thread::sleep(Duration::from_millis(150));
            }
        }
    }
    Err(format!(
        "Gecko remote agent did not start on port {port}: {last}"
    ))
}

fn shortcut_cmd(args: &[String]) -> Result<(), String> {
    if !args.is_empty() {
        return Err("usage: cross shortcut".to_string());
    }
    let path = shortcut::ensure_start_menu_shortcut()?;
    println!("{}", path.display());
    Ok(())
}

fn launch_gui(start: StartTarget) -> Result<(), String> {
    // Best effort: keep a Start Menu shortcut with the Cross AppUserModelID so
    // Windows pins and lists Cross under its own icon instead of Firefox.
    let _ = shortcut::ensure_start_menu_shortcut();
    let settings = Settings::load(&settings_path());
    let binary = resolve_gecko_binary(&settings)?;
    let engine_port = settings.remote_debugging_port;
    if port_in_use(engine_port) {
        return Err(format!(
            "remote_debugging_port {engine_port} is already in use. Close the other Gecko engine or change remote_debugging_port."
        ));
    }

    let server = server::start(server::Config {
        shell_html: EMBEDDED_SHELL.to_string(),
        settings_path: settings_path(),
        state_path: state_path(),
        port: 0,
        rdp_port: engine_port,
        open_browser: false,
    })?;

    let engine = GeckoEngine {
        binary: binary.clone(),
        remote_debugging_port: engine_port,
    };
    let engine_pid = match engine.launch("about:blank", &settings.profile_dir) {
        Ok(pid) => pid,
        Err(e) => {
            server.stop();
            return Err(format!("cannot launch Gecko engine: {e}"));
        }
    };
    if !wait_for_port(engine_port, Duration::from_secs(20)) {
        let _ = Command::new("taskkill")
            .args(["/PID", &engine_pid.to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        server.stop();
        return Err(format!(
            "Gecko engine did not open remote-debugging port {engine_port}. Check profile_dir and engine_path."
        ));
    }
    let opened = match &start {
        StartTarget::One(url) => server
            .open_initial_tab(url)
            .map(|_| ())
            .map_err(|e| format!("cannot open {url} in Gecko engine: {e}")),
        StartTarget::Restore(urls) => server
            .open_start_tabs(urls)
            .map_err(|e| format!("cannot restore saved tabs in Gecko engine: {e}")),
    };
    if let Err(e) = opened {
        server.stop();
        server.close_engine();
        return Err(e);
    }

    let host_profile = data_dir().join("gecko-shell-profile");
    if let Err(e) = prepare_host_profile(&host_profile) {
        server.stop();
        server.close_engine();
        return Err(e);
    }
    let host_port = match free_port() {
        Ok(p) => p,
        Err(e) => {
            server.stop();
            server.close_engine();
            return Err(e);
        }
    };
    let host_profile_arg = host_profile.to_string_lossy().to_string();
    let host_port_arg = host_port.to_string();
    let host = Command::new(&binary)
        .args([
            "-profile",
            &host_profile_arg,
            "--no-first-run",
            "--remote-debugging-port",
            &host_port_arg,
            "about:blank",
        ])
        .env("MOZ_REMOTE_SETTINGS_DISABLED", "1")
        .env("MOZ_CRASHREPORTER_DISABLE", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let host = match host {
        Ok(child) => child,
        Err(e) => {
            server.stop();
            server.close_engine();
            return Err(format!("cannot launch Gecko shell window: {e}"));
        }
    };
    server.set_host_pid(host.id());
    // Brand the window from its first frame: start before waiting on BiDi so
    // the taskbar never shows the default Firefox button during startup.
    let host_window = server.host_window();
    let brand_stop = Arc::new(AtomicBool::new(false));
    let brand_stop_thread = Arc::clone(&brand_stop);
    let brander = std::thread::spawn(move || {
        while !brand_stop_thread.load(Ordering::Relaxed) {
            let _ = host_window.enforce_identity();
            std::thread::sleep(Duration::from_millis(150));
        }
    });

    let mut host_client = match connect_bidi(host_port, Duration::from_secs(20)) {
        Ok(client) => client,
        Err(e) => {
            server.stop();
            server.close_engine();
            return Err(format!("Gecko shell window did not start: {e}"));
        }
    };
    let shell_context = match host_client.get_tree() {
        Ok(targets) if !targets.is_empty() => targets[0].id.clone(),
        Ok(_) => {
            server.stop();
            server.close_engine();
            return Err("Gecko shell window has no page context".to_string());
        }
        Err(e) => {
            server.stop();
            server.close_engine();
            return Err(format!("cannot inspect Gecko shell window: {e}"));
        }
    };
    if let Err(e) = host_client.navigate(&shell_context, &server.url) {
        server.stop();
        server.close_engine();
        return Err(format!("cannot load cross shell in Gecko window: {e}"));
    }
    // Firefox can open extra startup tabs after our first tree read. Keep only
    // the window hosting the cross shell.
    server.enforce_host_identity();
    for _ in 0..4 {
        std::thread::sleep(Duration::from_millis(250));
        server.enforce_host_identity();
        if let Ok(targets) = host_client.get_tree() {
            for extra in targets.iter().filter(|t| t.id != shell_context) {
                let _ = host_client.close_tab(&extra.id);
            }
        }
    }

    // Keep the host BiDi session alive and exit cross when the window closes.
    loop {
        std::thread::sleep(Duration::from_secs(1));
        // The branding thread re-applies icon and title while we watch the session.
        if let Err(e) = host_client.get_tree() {
            eprintln!("cross: shell window closed ({e})");
            break;
        }
    }
    brand_stop.store(true, Ordering::Relaxed);
    let _ = brander.join();
    // Quit path (shell close button or OS window X): snapshot live engine tabs
    // before shutting the engine down so the next launch can restore them.
    if let Err(e) = server.snapshot_session(&data_dir().join("session.json")) {
        eprintln!("cross: could not snapshot session on quit: {e}");
    }
    server.stop();
    server.close_engine();
    Ok(())
}

fn load_workspaces() -> Workspaces {
    std::fs::read(workspaces_path())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save_workspaces(w: &Workspaces) -> Result<(), String> {
    let path = workspaces_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(
        &path,
        serde_json::to_vec_pretty(w).expect("workspaces serialize"),
    )
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn prepare_host_profile_writes_zero_telemetry_policy() {
        let dir = std::env::temp_dir().join(format!("cross-host-profile-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        prepare_host_profile(&dir).expect("prepare host profile");
        let user_js = fs::read_to_string(dir.join("user.js")).expect("user.js");
        let prefs_js = fs::read_to_string(dir.join("prefs.js")).expect("prefs.js");
        for text in [&user_js, &prefs_js] {
            assert!(text.contains("toolkit.telemetry.enabled\", false"));
            assert!(text.contains("app.update.enabled\", false"));
            assert!(text.contains("app.update.disabledForTesting\", true"));
            assert!(text.contains("app.update.background.enabled\", false"));
            assert!(text.contains("extensions.systemAddon.update.enabled\", false"));
            assert!(text.contains("extensions.systemAddon.update.url\", \"\""));
            assert!(text.contains("extensions.update.enabled\", false"));
            assert!(text.contains("media.gmp-manager.url\", \"\""));
            assert!(text.contains("media.gmp-manager.updateEnabled\", false"));
            assert!(text.contains("media.gmp-widevinecdm.allow-chromium-update\", false"));
            assert!(text.contains("telemetry.fog.init_on_shutdown\", false"));
            assert!(!text.contains("toolkit.telemetry.fog.init_on_shutdown"));
            assert!(!text.contains("https://"));
            assert!(text.contains("toolkit.legacyUserProfileCustomizations.stylesheets\", true"));
        }
        assert!(dir.join("chrome/userChrome.css").exists());
        assert!(!dir.join("policies.json").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn start_target_prefers_explicit_url_then_saved_session_then_home() {
        let dir = std::env::temp_dir().join(format!("cross-start-target-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let session = dir.join("session.json");
        let mut settings = Settings::default();
        settings.home_url = "https://home.example".to_string();

        // No session yet: opens home.
        assert_eq!(
            start_target(None, &settings, &session).unwrap(),
            StartTarget::One("https://home.example".to_string())
        );
        // Explicit --url wins and resolves search text.
        assert_eq!(
            start_target(Some("rust lang".to_string()), &settings, &session).unwrap(),
            StartTarget::One("https://search.brave.com/search?q=rust+lang".to_string())
        );

        library::SessionStore {
            tabs: vec![
                library::SessionTab {
                    title: "One".into(),
                    url: "https://example.com/1".into(),
                },
                library::SessionTab {
                    title: "Blank".into(),
                    url: "   ".into(),
                },
                library::SessionTab {
                    title: "Two".into(),
                    url: "https://example.com/2".into(),
                },
            ],
        }
        .save(&session)
        .unwrap();

        // Saved tabs restore only when the setting is on and not overridden.
        assert_eq!(
            start_target(None, &settings, &session).unwrap(),
            StartTarget::Restore(vec![
                "https://example.com/1".to_string(),
                "https://example.com/2".to_string()
            ])
        );
        assert_eq!(
            start_target(Some("example.com".to_string()), &settings, &session).unwrap(),
            StartTarget::One("https://example.com".to_string())
        );
        settings.restore_session_on_start = false;
        assert_eq!(
            start_target(None, &settings, &session).unwrap(),
            StartTarget::One("https://home.example".to_string())
        );
        settings.home_url = String::new();
        assert_eq!(
            start_target(None, &settings, &session).unwrap(),
            StartTarget::One("about:blank".to_string())
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
