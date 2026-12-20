//! crust - a Rust browser shell around a Gecko engine.

mod engine;
mod features;
mod server;
mod settings;

use engine::{Engine, GeckoEngine};
use features::{classify, BrowserState, UrlbarTarget, Workspaces};
use settings::Settings;
use std::path::PathBuf;
use std::process::ExitCode;

fn data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("crust")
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

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Double-click / no args: open native GUI window.
    if args.is_empty() {
        return match gui_cmd(&[]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => { eprintln!("crust: {err}"); ExitCode::FAILURE }
        };
    }
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("crust: {err}");
            ExitCode::FAILURE
        }
    }
}


fn resolve_shell_path() -> Result<PathBuf, String> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let p = dir.join("crust-shell.html");
            if p.exists() { return Ok(p); }
        }
    }
    let p = std::env::current_dir().map_err(|e| e.to_string())?.join("crust-shell.html");
    if p.exists() { return Ok(p); }
    Err("crust-shell.html not found next to crust.exe or in the current folder. Put crust-shell.html beside crust.exe, then run again.".to_string())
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
        "help" | "--help" | "-h" => {
            println!("{USAGE}");
            Ok(())
        }
        other => Err(format!("unknown command '{other}'\n{USAGE}")),
    }
}

const USAGE: &str = "usage:
  crust
  crust gui [--port <n>]
  crust serve [--shell <path>] [--port <n>]
  crust settings show
  crust settings get <key>
  crust settings set <key> <value>
  crust open <url or search text>
  crust tab list
  crust tab new <url> [workspace]
  crust tab close <id>
  crust tab switch <id>
  crust tab activate <id>
  crust workspace list
  crust workspace new <name>
  crust session save
  crust session load";

fn settings_cmd(args: &[String]) -> Result<(), String> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let path = settings_path();
    let mut s = Settings::load(&path);
    match args.as_slice() {
        ["show"] => {
            print!("{}", toml::to_string_pretty(&s).expect("settings serializes"));
            Ok(())
        }
        ["get", key] => s
            .get(key)
            .map(|v| println!("{v}"))
            .ok_or_else(|| format!("unknown setting '{key}'")),
        ["set", key, value] => {
            s.set(key, value)?;
            s.save(&path).map_err(|e| format!("cannot write {path:?}: {e}"))?;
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
    let mut state = BrowserState::load(&state_path());

    let target = classify(&input);
    let url = match target {
        UrlbarTarget::Url(url) => url,
        UrlbarTarget::Search(query) => features::search_url(&query, &s.search_template),
    };

    let gecko = GeckoEngine {
        binary: s.engine_path.clone(),
        remote_debugging_port: s.remote_debugging_port,
    };
    let rdp = gecko.rdp();
    match rdp.new_target(&url) {
        Ok(t) => {
            let id = state.open_tab(&url, "default");
            state.set_engine_id(id, &t.id);
            state.record_visit(&url);
            state.save(&state_path()).map_err(|e| e.to_string())?;
            println!("opened in running engine: {}", t.url);
        }
        Err(_) => match gecko.launch(&url, &s.profile_dir) {
            Ok(pid) => {
                let id = state.open_tab(&url, "default");
                state.record_visit(&url);
                state.save(&state_path()).map_err(|e| e.to_string())?;
                println!("launched {} engine (pid {pid}) for tab {id}: {url}", gecko.name());
            }
            Err(e) => {
                let id = state.open_tab(&url, "default");
                state.record_visit(&url);
                state.save(&state_path()).map_err(|e| e.to_string())?;
                println!("tab {id} recorded, engine not launched: {e}");
            }
        },
    }
    Ok(())
}

fn tab_cmd(args: &[String]) -> Result<(), String> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let s = Settings::load(&settings_path());
    let gecko = GeckoEngine {
        binary: s.engine_path.clone(),
        remote_debugging_port: s.remote_debugging_port,
    };
    let rdp = gecko.rdp();
    let mut state = BrowserState::load(&state_path());

    match args.as_slice() {
        ["list"] => {
            // Prefer engine targets; fall back to local state if engine isn't running.
            match rdp.list_targets() {
                Ok(targets) => {
                    if targets.is_empty() {
                        println!("no tabs");
                    } else {
                        for t in &targets {
                            println!("{}  {:<12} {}", t.id, t.r#type, t.url);
                            if !t.title.is_empty() {
                                println!("     {}", t.title);
                            }
                        }
                    }
                    return Ok(());
                }
                Err(e) => {
                    eprintln!("crust: engine not reachable ({e}), showing local state");
                }
            }
            if state.tabs.is_empty() {
                println!("no tabs");
                return Ok(());
            }
            for t in &state.tabs {
                let marker = if state.active_tab == Some(t.id) { "*" } else { " " };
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

            // Open in the engine first.
            match rdp.new_target(url) {
                Ok(t) => {
                    let id = state.open_tab(url, ws);
                    state.set_engine_id(id, &t.id);
                    state.save(&state_path()).map_err(|e| e.to_string())?;
                    println!("opened tab {id} ({}) in workspace '{ws}'", t.url);
                    return Ok(());
                }
                Err(e) => {
                    eprintln!("crust: engine not reachable ({e}), recording locally only");
                }
            }
            let id = state.open_tab(url, ws);
            state.save(&state_path()).map_err(|e| e.to_string())?;
            println!("opened tab {id} in workspace '{ws}' (engine not running)");
            Ok(())
        }
        // `tab list` prints engine target ids for engine tabs, so accept both:
        // a numeric local id, or the engine's own id string.
        ["close", raw] => {
            if let Ok(id) = raw.parse::<u64>() {
                let engine_id = state.tab(id).and_then(|t| t.engine_id.clone());
                if let Some(engine_id) = engine_id {
                    if let Err(e) = rdp.close_target(&engine_id) {
                        eprintln!("crust: could not close engine tab {engine_id}: {e}");
                    }
                }
                if !state.close_tab(id) {
                    return Err(format!("no tab {id}"));
                }
                state.save(&state_path()).map_err(|e| e.to_string())?;
                println!("closed tab {id}");
                return Ok(());
            }
            rdp.close_target(raw)
                .map_err(|e| format!("could not close engine tab {raw}: {e}"))?;
            state.close_by_engine_id(raw);
            state.save(&state_path()).map_err(|e| e.to_string())?;
            println!("closed tab {raw}");
            Ok(())
        }
        ["switch" | "activate", raw] => {
            if let Ok(id) = raw.parse::<u64>() {
                if !state.switch_tab(id) {
                    return Err(format!("no tab {id}"));
                }
                if let Some(engine_id) = state.tab(id).and_then(|t| t.engine_id.clone()) {
                    if let Err(e) = rdp.activate_target(&engine_id) {
                        eprintln!("crust: could not switch engine tab {engine_id}: {e}");
                    }
                }
                state.save(&state_path()).map_err(|e| e.to_string())?;
                println!("active tab {id}");
                return Ok(());
            }
            rdp.activate_target(raw)
                .map_err(|e| format!("could not switch engine tab {raw}: {e}"))?;
            state.switch_by_engine_id(raw);
            state.save(&state_path()).map_err(|e| e.to_string())?;
            println!("active tab {raw}");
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
            println!("saved {} tab(s) to {}", state.tabs.len(), state_path().display());
            Ok(())
        }
        ["load"] => {
            let loaded = BrowserState::load(&state_path());
            println!("restored {} tab(s), active {:?}", loaded.tabs.len(), loaded.active_tab);
            Ok(())
        }
        _ => Err(format!("bad session arguments\n{USAGE}")),
    }
}

fn serve_cmd(args: &[String]) -> Result<(), String> {
    let mut shell: Option<PathBuf> = None;
    let mut port: u16 = 9223; // 9222 stays reserved for the engine RDP port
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
                port = p.parse().map_err(|_| format!("'{p}' is not a port number"))?;
            }
            other => return Err(format!("unknown serve argument '{other}'")),
        }
        i += 1;
    }
    let shell_path = match shell {
        Some(p) => p,
        None => resolve_shell_path()?,
    };
    let settings = Settings::load(&settings_path());
    server::serve(server::Config {
        shell_path,
        settings_path: settings_path(),
        state_path: state_path(),
        port,
        rdp_port: settings.remote_debugging_port,
        open_browser: true,
    })
}

fn gui_cmd(args: &[String]) -> Result<(), String> {
    let mut port: u16 = 9223;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--port" => {
                i += 1;
                let p = args.get(i).ok_or("missing number after --port")?;
                port = p.parse().map_err(|_| format!("'{p}' is not a port number"))?;
            }
            other => return Err(format!("unknown gui argument '{other}'")),
        }
        i += 1;
    }
    let shell_path = resolve_shell_path()?;
    let settings = Settings::load(&settings_path());
    let handle = server::start(server::Config {
        shell_path,
        settings_path: settings_path(),
        state_path: state_path(),
        port,
        rdp_port: settings.remote_debugging_port,
        open_browser: false,
    })?;
    launch_gui_window(&handle.url)?;
    handle.stop();
    Ok(())
}

fn launch_gui_window(url: &str) -> Result<(), String> {
    use tao::event::{Event, WindowEvent};
    use tao::event_loop::{ControlFlow, EventLoop};
    use tao::window::WindowBuilder;
    use wry::WebViewBuilder;

    let event_loop = EventLoop::new();
    let window = WindowBuilder::new()
        .with_title("crust")
        .with_inner_size(tao::dpi::LogicalSize::new(1180.0, 760.0))
        .build(&event_loop)
        .map_err(|e| format!("cannot create window: {e}"))?;

    let _webview = WebViewBuilder::new(&window)
        .with_url(url)
        .build()
        .map_err(|e| format!("cannot create webview: {e}"))?;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        if let Event::WindowEvent { event: WindowEvent::CloseRequested, .. } = event {
            *control_flow = ControlFlow::Exit;
        }
    });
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
    std::fs::write(&path, serde_json::to_vec_pretty(w).expect("workspaces serialize"))
        .map_err(|e| e.to_string())
}
