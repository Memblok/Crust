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
crust settings show
crust settings set <key> <value>
crust settings get <key>
crust open <url or search text>
crust tab list | new <url> [workspace] | close <id> | switch <id>
crust workspace list | new <name>
crust session save | load
crust serve [--shell <path>] [--port <n>]
```

Settings: `engine_path`, `profile_dir`, `remote_debugging_port`,
`search_template` (must contain `{}`), `vertical_tabs`, `workspaces_enabled`,
`override_page_shortcuts`, `theme_accent`.

## Run (real-time web result/progress)

- **Windows:** double-click crust.exe (keep crust-shell.html in the same folder). It starts a local dashboard and opens it in your browser. Type a URL and press **Open** to launch Zen/Gecko; status/tabs update live.
- Terminal: crust serve then open http://127.0.0.1:9223/.
- Icon: ssets/crust.ico (cookie/crunch).

## Shell UI + API

`crust serve` starts the shell UI on `http://127.0.0.1:9223/` (default port;
9222 stays reserved for the engine RDP port):

```
crust serve --shell ..\..\agent-085aeeba-81a9-462a-bc66-e3673e0aeaa6\crust-shell.html
```

| Endpoint | Method | Returns |
|---|---|---|
| `/` | GET | `crust-shell.html` |
| `/api/settings` | GET | current settings as JSON (from `settings.toml`) |
| `/api/settings` | POST | validates + writes `settings.toml`, returns saved JSON; 400 with `{"error": ...}` on bad input |
| `/api/status` | GET | `{"engine": "connected"\|"offline", "tabs": N}` â€” probes the RDP port |

The shell uses these endpoints when opened over `http(s)://` (live settings sync,
status dot turns accent-colored when the engine is reachable). Opened as a
`file://` page, it falls back to `localStorage` and stays fully testable.

## Build & test

```
cargo build --release
cargo test
```

## Honest limits

- The engine is launched as a separate process; `crust` now speaks the Remote
  Debugging Protocol over HTTP, so `crust tab list|new|close|switch|activate`
  will drive tabs inside a running Zen/Firefox engine on
  `--remote-debugging-port`. If the engine isn't running, commands fall back to
  the local state file and report honestly.
- Upgrade: route tab commands through the RDP WebSocket (`webSocketDebuggerUrl`)
  for full page control (navigate, evaluate JS, read DOM).
- Linking Gecko *inside* the Rust process would require building Firefox from
  source (Rust + C++, tens of GB, hours); this project uses an installed Gecko
  build instead.

