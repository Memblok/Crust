# Web-Rust â€” `crust`

A browser shell written in Rust. `crust` owns settings, tabs, workspaces, session
restore and urlbar logic; rendering, networking and the sandbox stay inside a
**Gecko engine process** (the same engine Firefox and Zen Browser use).

```mermaid
flowchart LR
    A["crust (Rust)"] -->|"spawn -profile / --remote-debugging-port"| B["Gecko engine<br/>zen.exe / firefox.exe"]
    A --> C["settings.toml"]
    A --> D["state.json<br/>tabs + history"]
    A --> E["workspaces.json"]
```

## Layout

| Path | Role |
|---|---|
| `src/main.rs` | CLI: `settings`, `open`, `tab`, `workspace`, `session`, `serve` |
| `src/settings.rs` | typed settings, TOML load/save, validated `set` |
| `src/engine.rs` | `Engine` trait + `GeckoEngine` launcher, RDP client |
| `src/features.rs` | tabs, workspaces, session (de)serialization, urlbar classification |
| `src/server.rs` | local HTTP server: serves the shell UI, settings + status API |

Data lives in `%LOCALAPPDATA%\crust\`.

## Commands

```
crust
crust gui [--port <n>]
crust serve [--shell <path>] [--port <n>]
crust settings show
crust settings set <key> <value>
crust settings get <key>
crust open <url or search text>
crust tab list | new <url> [workspace] | close <id> | switch <id> | activate <id>
crust workspace list | new <name>
crust session save | load
```

Settings: `engine_path`, `profile_dir`, `remote_debugging_port`,
`search_template` (must contain `{}`), `home_url`, `theme_mode` (dark/light/system),
`theme_accent`, `compact_mode`, `font_size`, `vertical_tabs`, `workspaces_enabled`,
`show_tab_previews`, `restore_session_on_start`, `confirm_before_quit`,
`override_page_shortcuts`.

## Run (real-time web result/progress)

- **Windows (GUI window mode):** double-click `crust.exe` (keep `crust-shell.html` in the same folder). It opens a native **crust** window (WebView) with the dashboard.
- Terminal: `crust gui` (native window) or `crust serve` (opens in your default browser) then use `http://127.0.0.1:9223/`.
- Type a URL and press **Open** to launch Zen/Gecko; status/tabs update live.
- Settings menu (Appearance / Behaviour / System) is inside the app and saves to `%LOCALAPPDATA%\crust\settings.toml`.
- Icon: `assets/crust.ico` (cookie/crunch).

## Shell UI + API

`crust serve` starts the shell UI on `http://127.0.0.1:9223/` (default port;
9222 stays reserved for the engine RDP port):

```
crust serve --shell ..\..\agent-085aeeba-81a9-462a-bc66-e3673e0aeaa6\crust-shell.html
```

| Endpoint | Method | Returns |
|---|---|---|
| `/` | GET | `crust-shell.html` (GUI/dashboard) |
| `/api/settings` | GET | current settings as JSON (from `settings.toml`) |
| `/api/settings` | POST | validates + writes `settings.toml`, returns saved JSON; 400 with `{"error": ...}` on bad input |
| `/api/status` | GET | `{"engine": "connected"|"offline", "tabs": N}` - probes RDP port |
| `/api/tabs` | GET | live engine tab list (title/url/type) |
| `/api/open` | POST | `{"url":"..."}` opens URL/search in running engine or launches engine |

The shell uses these endpoints when opened over `http(s)://` (live settings sync,
status dot turns accent-colored when the engine is reachable). Opened as a
`file://` page, it falls back to `localStorage` and stays fully testable.

## Build & test

```
cargo build --release
cargo test
```

## Honest limits

- GUI mode uses system WebView (Edge WebView2 on Windows). If GUI fails to open, install WebView2 Runtime and run `crust gui`.
- The engine is launched as a separate process; `crust` speaks the Remote
  Debugging Protocol over HTTP, so `crust tab list|new|close|switch|activate`
  drives tabs inside a running Zen/Firefox engine on
  `--remote-debugging-port`. If the engine is not running, commands fall back to
  local state and report honestly.
- No WebSocket RDP yet (no full page control/navigate/evaluate/read DOM from crust).
- Linking Gecko *inside* the Rust process would require building Firefox from
  source (Rust + C++, tens of GB, hours); this project uses an installed Gecko
  build instead.

