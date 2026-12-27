# Web-Rust — `cjoxdu`

`cjoxdu` is a Rust browser shell rendered by plain Gecko (Mozilla Firefox).
It uses its own tab strip, workspaces, split view, command palette and settings
dialog. It does not use WebView2, `wry`, `tao`, or Zen. Pages and browser input
run through an installed Firefox binary over WebDriver BiDi.

```mermaid
flowchart LR
    A["cjoxdu.exe (Rust)"] -->|"localhost HTTP + JSON"| B["crust-shell.html<br/>in a Gecko window with hidden chrome"]
    A -->|"WebDriver BiDi"| C["headless Firefox engine<br/>gecko-profile"]
    B -->|"viewport screenshots + input"| A
    A --> D["settings.toml / state.json"]
    A --> E["workspaces.json"]
```

## How the GUI runs

`cjoxdu` and `cjoxdu gui` start three pieces:

1. A local HTTP server on `127.0.0.1` serves the embedded `crust-shell.html`
   and exposes the bridge API below.
2. A headless Mozilla Firefox process (`--headless`) is the rendering engine.
   It uses `profile_dir` and `remote_debugging_port` (default `9222`), and
   `cjoxdu` drives it through its WebDriver BiDi endpoint.
3. A normal Mozilla Firefox window opens the local shell page. A separate
   profile (`%LOCALAPPDATA%\cjoxdu\gecko-shell-profile`) with `userChrome.css`
   hides Firefox's toolbars and sidebars so only the cjoxdu shell is visible.

The shell paints the active engine tab as a polled screenshot and forwards
pointer, wheel and keyboard input to the headless engine. Tabs are owned by
the engine and synced from `/api/tabs`. At startup the engine's blank tab is
navigated to the requested URL, extra startup tabs are closed, and stale shell
sessions are ignored in served mode.

## Layout

| Path | Role |
|---|---|
| `src/main.rs` | CLI, Gecko binary lookup, engine and hidden-chrome host launch, profile setup |
| `src/engine.rs` | WebDriver BiDi client, reconnecting `EngineLink`, headless `GeckoEngine` launcher and prefs |
| `src/server.rs` | Local HTTP server, request guard, shell bridge and tab/navigation/input routes |
| `src/settings.rs` | Typed settings, TOML load/save, validated `set` |
| `src/features.rs` | URL/search resolution and local tab/workspace state bookkeeping |
| `crust-shell.html` | Browser UI, compiled into `cjoxdu.exe` with `include_str!` |
| `assets/cjoxdu.ico` | Windows icon embedded by `build.rs` |

Data lives in `%LOCALAPPDATA%\cjoxdu\`:

- `settings.toml`, `state.json`, `workspaces.json` — configuration and CLI bookkeeping.
- `gecko-profile\` — headless Gecko engine profile (cookies/cache/site storage).
- `gecko-shell-profile\` — Firefox host window profile with hidden-chrome CSS.
- `webview2\`, `profile\`, `shell-profile\` — leftovers from earlier builds, unused.

## Commands

```
cjoxdu                                    hide-chrome Gecko window at home_url
cjoxdu gui [--url <url or search text>]   hide-chrome Gecko window
cjoxdu open <url or search text>          record visit and open the GUI at that address
cjoxdu settings show
cjoxdu settings get <key>
cjoxdu settings set <key> <value>
cjoxdu tab list
cjoxdu tab new <url> [workspace]
cjoxdu tab close <id>
cjoxdu tab switch <id>
cjoxdu workspace list | new <name>
cjoxdu session save | load
cjoxdu serve [--shell <path>] [--port <n>]   legacy shell/API dev server
```

`cjoxdu settings`: `engine_path`, `profile_dir`, `remote_debugging_port`,
`search_template` (must contain `{}`), `home_url`, `theme_mode`
(`dark`/`light`/`system`), `theme_accent`, `compact_mode`, `font_size`,
`vertical_tabs`, `workspaces_enabled`, `show_tab_previews`,
`restore_session_on_start`, `confirm_before_quit`, `override_page_shortcuts`.

Used live:

- `engine_path` — Firefox binary. Empty auto-detects standard Windows install
  locations, including `%LOCALAPPDATA%\Programs\Mozilla Firefox\core\firefox.exe`.
  A path ending in `zen.exe` is rejected.
- `profile_dir`, `remote_debugging_port` — headless engine profile and BiDi port.
- `home_url` — initial page when no `--url` is given.
- `search_template` - used when address-bar input is search text; defaults to
  Brave Search (`https://search.brave.com/search?q={}`).
- `theme_accent` — CSS accent color applied by the shell.
- `override_page_shortcuts` — lets cjoxdu capture page shortcuts listed in the shell.

The remaining settings are stored and editable but do not change the running
shell yet.

## Shell and Gecko engine

- **Engine tabs** are real Firefox tabs. The shell polls `/api/tabs` every 2 s
  for tabs and popups opened by pages. `New tab` creates an empty shell tab
  until you enter an address; navigating that tab creates/binds an engine tab.
- **Rendering** polls `/api/view` every 350 ms for a PNG screenshot of the
  active pane. The engine viewport is resized to the pane size.
- **Input** forwards clicks, wheel scroll and keyboard keys through
  `/api/input` as WebDriver BiDi actions. Typing in the shell address bar and
  pressing Enter calls `/api/open` on the active engine context.
- **Shell controls** include workspaces, vertical tabs, split view (up to four
  panes), tab drag-to-split, command palette, settings dialog, back/forward/
  reload, and keyboard shortcuts (`Ctrl+L`, `Ctrl+K`, `Ctrl+T`, `Ctrl+W`,
  `Ctrl+R`, `Ctrl+\`, `Ctrl+,`, and others defined in `crust-shell.html`).
- **Startup** writes engine prefs that disable restore-from-crash and startup
  UI, navigates the initial blank engine tab to the requested URL, and closes
  extra startup tabs.

## Dev server: `cjoxdu serve` + API

```
cjoxdu serve --shell ..\..\agent-085aeeba-81a9-462a-bc66-e3673e0aeaa6\crust-shell.html
```

`cjoxdu serve` serves the shell (embedded by default, or `--shell <path>`) on
`http://127.0.0.1:9223/` (or the next free port) and opens it in the default
browser. It does not launch an engine by itself; it connects to a Gecko remote
agent on `remote_debugging_port` when one is available. If you open a page and
no engine is reachable, `/api/open` launches the configured Gecko binary
headless at `about:blank`, then the shell connects and opens the page.

| Endpoint | Method | Returns |
|---|---|---|
| `/` | GET | shell HTML |
| `/api/settings` | GET | current settings as JSON |
| `/api/settings` | POST | validates and writes `settings.toml`; 400 with `{"error": ...}` on bad input |
| `/api/status` | GET | `{"engine": "connected"\|"offline", "tabs": N}` |
| `/api/tabs` | GET | `{"ok": true, "tabs": [{"id", "title", "url", "type", "opener"}]}` |
| `/api/view` | GET | `?context=<id>&w=<px>&h=<px>` → `{"ok", "context", "dataUrl", "title", "url"}` with a PNG data URL |
| `/api/open` | POST | `{"url":"...", "context":"..."}`; navigates that engine context, or creates a new engine tab when `context` is omitted/not running |
| `/api/navigate` | POST | `{"context":"...", "action":"back"\|"forward"\|"reload"\|"navigate", "url":"..."}` |
| `/api/input` | POST | `{"context":"...", "actions":[...], "activate":true}` with a WebDriver BiDi input action array |
| `/api/close` | POST | `{"context":"..."}` closes that engine tab |

Requests must use a localhost `Host`; POST body requests must be
`application/json` and same-origin (or have no `Origin`).

## Build and test

```
cargo build --release
cargo test
```

`cargo test` covers BiDi protocol parsing and a mock remote agent, Gecko engine
naming, settings validation and local feature/state logic.

Playwright tests live in `C:\Users\LOQ\OpenBot\Agents\agent-085aeeba-81a9-462a-bc66-e3673e0aeaa6`:

```
npm test -- --reporter=line
```

`tests/engine-served.spec.ts` tests the served shell against a mocked API
(including ignoring stale sessions and dropping seed tabs);
`tests/cjoxdu.spec.ts` tests the offline `file://` shell fallback.

## Honest limits

- Requires an installed recent Mozilla Firefox with WebDriver BiDi support.
  No bundled browser, no WebView2 fallback, no Zen. Tested with Firefox 162.0.2.
  Auto-detection covers common Windows install paths; otherwise set
  `engine_path`.
- Two Firefox processes run: a normal host window with hidden Firefox chrome
  and a headless content engine. The host window's OS title still ends in
  `— Mozilla Firefox`.
- Pages are polled screenshots, not a native compositor. Display latency is
  about one frame poll (~350 ms); video, animation and smooth scrolling are
  not real-time.
- Engine chrome UI — tooltips, native menus, file pickers, permission prompts,
  dialogs and downloads UI — is not visible in the shell pane.
- Pointer input is click-only; drag and text selection are not forwarded.
  Keyboard input forwards key press/release pairs; IME composition is ignored.
  Shell shortcuts require the hidden-chrome host window to have focus.
- `remote_debugging_port` can serve one local engine. A second launch fails
  while that port is in use.
- Live tabs belong to the headless engine and are not restored across launches.
  `cjoxdu tab ...`, `workspace ...` and `session ...` edit `state.json` /
  `workspaces.json` bookkeeping only; they do not control live tabs.
- Shell workspaces, split layout and added tabs live for the session only.
  History, bookmarks, downloads panel, find-in-page and profile management UI
  are not implemented.
- `cjoxdu serve` dev mode opens the shell in your default browser, not in the
  hide-chrome host window. Its page rendering has the same screenshot/input
  limits.
