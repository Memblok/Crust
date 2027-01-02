# Web-Rust — `cross`

`cross` is a Rust browser shell rendered by plain Gecko (Mozilla Firefox).
It uses its own tab strip, workspaces, split view, command palette and settings
dialog. It does not use WebView2, `wry`, `tao`, or Zen. Pages and browser input
run through an installed Firefox binary over WebDriver BiDi.

```mermaid
flowchart LR
    A["cross.exe (Rust)"] -->|"localhost HTTP + JSON"| B["cross-shell.html<br/>in a Gecko window with hidden chrome"]
    A -->|"WebDriver BiDi"| C["headless Firefox engine<br/>gecko-profile"]
    B -->|"viewport screenshots + input"| A
    A --> D["settings.toml / state.json"]
    A --> E["workspaces.json"]
```

## How the GUI runs

`cross` and `cross gui` start three pieces:

1. A local HTTP server on `127.0.0.1` serves the embedded `cross-shell.html`
   and exposes the bridge API below.
2. A headless Mozilla Firefox process (`--headless`) is the rendering engine.
   It uses `profile_dir` and `remote_debugging_port` (default `9222`), and
   `cross` drives it through its WebDriver BiDi endpoint.
3. A normal Mozilla Firefox window opens the local shell page. A separate
   profile (`%LOCALAPPDATA%\cross\gecko-shell-profile`) with `userChrome.css`
   hides Firefox's toolbars and sidebars so only the cross shell is visible.
   `cross` then owns that window's desktop identity: it applies the embedded
   `assets/cross.ico` as the big and small window icon, keeps the window title
   set to `Cross`, and tags the window with the `Cross.Browser` AppUserModelID
   plus relaunch command/icon/name so the taskbar and jump list present Cross
   rather than Firefox. Branding starts right after the Firefox host process is
   spawned, so the window gets the Cross icon and title within about 150 ms of
   its first frame, and setting the AppUserModelID recreates the taskbar button
   so Windows regroups it under Cross. The shell keeps `document.title` fixed
   to `Cross` so page and tab changes do not push Firefox titles into the
   taskbar. On startup `cross` also creates or refreshes a per-user
   Start Menu shortcut (`%APPDATA%\Microsoft\Windows\Start Menu\Programs\Cross.lnk`)
   pointing at `cross.exe` with the same `Cross.Browser` AppUserModelID and icon,
   so Windows search, pinning and the jump list treat Cross as its own app.
   Release builds use the Windows GUI subsystem, so double-clicking `cross.exe`
   starts without a console window; CLI commands attach to the parent console
   for output.

The shell paints the active engine tab as a polled screenshot and forwards
pointer, wheel and keyboard input to the headless engine. Tabs are owned by
the engine and synced from `/api/tabs`. At startup, with no explicit `--url`,
`restore_session_on_start` enabled and tabs in `session.json`, the engine opens
every saved tab; otherwise the engine's blank tab is navigated to `home_url`.
Extra startup tabs are closed, and stale shell sessions are ignored in served
mode. `--url` (or `cross open`) opens only that one URL.

## Layout

| Path | Role |
|---|---|
| `src/main.rs` | CLI, Gecko binary lookup, engine and hidden-chrome host launch, profile setup |
| `src/engine.rs` | WebDriver BiDi client, reconnecting `EngineLink`, headless `GeckoEngine` launcher and prefs |
| `src/server.rs` | Local HTTP server, request guard, shell bridge and tab/navigation/input routes |
| `src/window.rs` | Host window controls and Cross icon, title and taskbar identity |
| `src/shortcut.rs` | Start Menu shortcut with the Cross AppUserModelID |
| `src/settings.rs` | Typed settings, TOML load/save, validated `set` |
| `src/features.rs` | URL/search resolution and local tab/workspace state bookkeeping |
| `src/library.rs` | JSON-backed history, bookmarks, downloads, tab pin/mute flags, session snapshots, suspended workspaces and permission rules |
| `cross-shell.html` | Browser UI, compiled into `cross.exe` with `include_str!` |
| `assets/cross.ico`, `assets/cross-256.png` | Multi-resolution Windows icon (16 to 256 px) embedded by `build.rs` and its 256 px preview |

Data lives in `%LOCALAPPDATA%\cross\`:

- `settings.toml`, `state.json`, `workspaces.json` - configuration and CLI bookkeeping.
- `history.json`, `bookmarks.json`, `downloads.json`, `tab-flags.json` - bridge API library data.
- `session.json`, `suspended.json`, `permissions.json` - saved session tabs, suspended workspaces and granted/denied permission rules.
- `gecko-profile\` — headless Gecko engine profile (cookies/cache/site storage).
- `gecko-shell-profile\` — Firefox host window profile with hidden-chrome CSS.
- `webview2\`, `profile\`, `shell-profile\` — leftovers from earlier builds, unused.

## Commands

```
cross                                    hide-chrome Gecko window at home_url
cross gui [--url <url or search text>]   hide-chrome Gecko window
cross shortcut                           create or refresh the Start Menu shortcut
cross open <url or search text>          record visit and open the GUI at that address
cross settings show
cross settings get <key>
cross settings set <key> <value>
cross tab list
cross tab new <url> [workspace]
cross tab close <id>
cross tab switch <id>
cross workspace list | new <name>
cross session save | load
cross serve [--shell <path>] [--port <n>]   legacy shell/API dev server
```

`cross settings`: `engine_path`, `profile_dir`, `remote_debugging_port`,
`search_template` (must contain `{}`), `home_url`, `theme_mode`
(`dark`/`light`/`system`), `theme_accent`, `compact_mode`, `font_size`,
`vertical_tabs`, `workspaces_enabled`, `show_tab_previews`,
`restore_session_on_start`, `confirm_before_quit`, `override_page_shortcuts`.

Used live:

- `engine_path` — Firefox binary. Empty auto-detects standard Windows install
  locations, including `%LOCALAPPDATA%\Programs\Mozilla Firefox\core\firefox.exe`.
  A path ending in `zen.exe` is rejected.
- `profile_dir`, `remote_debugging_port` — headless engine profile and BiDi port.
- `home_url` — initial page when no `--url` is given and no session is restored.
- `restore_session_on_start` — GUI startup opens tabs saved in `session.json`
  instead of `home_url` when no `--url` is given.
- `confirm_before_quit` — read by the shell from `/api/settings` or
  `/api/session`; the shell shows its own confirm dialog before calling
  `/api/window {"action":"close"}`.
- `search_template` - used when address-bar input is search text and for the
  omnibox search suggestion; defaults to Brave Search
  (`https://search.brave.com/search?q={}`).
- `theme_accent` — CSS accent color applied by the shell.
- `override_page_shortcuts` — lets cross capture page shortcuts listed in the shell.

The remaining settings are stored and editable but do not change the running
shell yet.

## Shell and Gecko engine

- **Engine tabs** are real Firefox tabs. The shell polls `/api/tabs` every 2 s
  for tabs and popups opened by pages. `New tab` creates an empty shell tab
  until you enter an address; navigating that tab creates/binds an engine tab.
- **Rendering** polls `/api/view` every 600 ms for a PNG screenshot of the
  active pane. The engine viewport is resized to the pane size. The response
  also carries `loading`, driven by BiDi navigation/load events.
- **Input** forwards clicks, wheel scroll and keyboard keys through
  `/api/input` as WebDriver BiDi actions. Typing in the shell address bar and
  pressing Enter calls `/api/open` on the active engine context.
- **Shell controls** include workspaces, vertical tabs, split view (up to four
  panes), tab drag-to-split, command palette, settings dialog, back/forward/
  reload, and keyboard shortcuts (`Ctrl+L`, `Ctrl+K`, `Ctrl+T`, `Ctrl+W`,
  `Ctrl+R`, `Ctrl+\`, `Ctrl+,`, and others defined in `cross-shell.html`).
- **Startup** writes engine prefs that disable restore-from-crash and startup
  UI, opens the requested URL or saved session tabs, and closes extra startup
  tabs.
- **Quit** snapshots the live engine tabs (excluding `about:blank`) to
  `session.json` before engine shutdown on every quit path the host can observe:
  the shell close button (`/api/window {"action":"close"}`) and the OS window X.

## Dev server: `cross serve` + API

```
cross serve --shell path\to\cross-shell.html
```

`cross serve` serves the shell (embedded by default, or `--shell <path>`) on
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
| `/api/tabs` | GET | `{"ok": true, "tabs": [{"id", "title", "url", "type", "opener", "pinned", "muted", "loading"}]}` |
| `/api/view` | GET | `?context=<id>&w=<px>&h=<px>` → `{"ok", "context", "dataUrl", "title", "url", "loading"}` with a PNG data URL |
| `/api/open` | POST | `{"url":"...", "context":"..."}`; navigates that engine context, or creates a new engine tab when `context` is omitted/not running |
| `/api/navigate` | POST | `{"context":"...", "action":"back"\|"forward"\|"reload"\|"navigate", "url":"..."}` → `{"ok":true,"loading":bool}`; `navigate` records history |
| `/api/input` | POST | `{"context":"...", "actions":[...], "activate":true}` with a WebDriver BiDi input action array |
| `/api/close` | POST | `{"context":"..."}` closes that engine tab and forgets its pin/mute flags |
| `/api/history` | GET | `?q=<search>&limit=<n>` → `{"ok", "count", "entries":[{"id","url","title","visited_at"}]}` newest first |
| `/api/history` | DELETE | `?id=<n>` removes one (`{"ok","removed":1}`); no `id` clears all (`{"ok","removed":N}`) |
| `/api/bookmarks` | GET | `{"ok", "count", "bookmarks":[{"id","url","title","folder","created_at"}]}` newest first |
| `/api/bookmarks` | POST | `{"action":"add","url","title?","folder?"}` → `{"ok","bookmark"}`; `{"action":"update","id","url?","title?","folder?"}` → `{"ok","bookmark"}`; `{"action":"remove","id"}` → `{"ok","removed":true}` |
| `/api/downloads` | GET | `{"ok", "count", "downloads":[{"id","url","filename","path","status","received_bytes","total_bytes","created_at"}]}` newest first |
| `/api/downloads` | POST | `{"action":"add","url","filename?","path?","status?","received_bytes?","total_bytes?"}` → `{"ok","download"}`; `{"action":"update"\|"status","id","status"}` or `pause`/`resume`/`cancel`/`complete`/`fail` + `id` → `{"ok","download"}`; `remove` + `id` → `{"ok","removed":true}`; `clear` → `{"ok","removed":N}` |
| `/api/find` | POST | `{"context":"...", "query":"...", "backwards?":false, "caseSensitive?":false, "wholeWord?":false}` → `{"ok","found":bool}`; empty query clears selection |
| `/api/stop` | POST | `{"context":"..."}` stops the active load via page `window.stop()` → `{"ok","stopped":true,"loading":false}` |
| `/api/duplicate` | POST | `{"context":"..."}` opens a new engine tab at that context's URL → `{"ok","context":new_id,"source":old_id,"url"}` |
| `/api/pin` | POST | `{"context":"...", "pinned?":bool}`; omitting `pinned` toggles → `{"ok","context","pinned":bool}` |
| `/api/mute` | POST | `{"context":"...", "muted?":bool}`; omitting `muted` toggles → `{"ok","context","muted":bool}` |
| `/api/suggest` | GET | `?q=<encoded>&limit=<n default 8 clamp 1..20>` → `{"ok":true,"query":"...","suggestions":[{"kind":"bookmark"\|"history"\|"search"\|"url","title","url"}]}`; case-insensitive substring on bookmarks + history titles/URLs, deduped by exact URL (bookmark wins), prefix matches first, then bookmarks then newest visits, capped by `limit`; if room, appends one `url` (host/URL input) or `search` (`search_template`) suggestion; empty `q` returns `[]` |
| `/api/session` | GET | `{"ok":true,"restore_session_on_start":bool,"confirm_before_quit":bool,"saved":{"tabs":[{"title","url"}],"count":N}}` |
| `/api/session` | POST | `{"action":"save"}` snapshots live engine tabs (no `about:blank`) → `{"ok":true,"saved":N,"tabs":[...]}`; `{"action":"restore"}` opens every saved URL as engine tabs → `{"ok":true,"restored":[{"context","title","url"}],"failed":[{"url","error"}],"count":N}` (failed entries stay in `session.json`; `ok:false` + `error` if any fail); `{"action":"clear"}` clears the snapshot |
| `/api/suspend` | GET | `{"ok":true,"count":N_workspaces,"workspaces":[{"workspace","count","tabs":[{"title","url"}]}]}` |
| `/api/suspend` | POST | `{"action":"suspend","workspace":"work","contexts":["ctx-1"]}` snapshots matching live tabs, closes those engine tabs, merges into the workspace list deduped by URL, saves → `{"ok","workspace","count","suspended":[{"title","url"}],"failed":[{"context","error"}]}` (`ok:false` + `error` if any close failed; successful closes stay suspended); `{"action":"resume","workspace":"work"}` reopens saved URLs via `engine.create_tab`, removes reopened entries, keeps failed ones → `{"ok","workspace","count","restored":[{"context","title","url"}],"failed":[{"url","error"}]}` |
| `/api/file-picker` | GET | `{"ok":true,"count":N,"dialogs":[{"id":"fd-1","context":"ctx-1","multiple":false}]}` for pending BiDi `input.fileDialogOpened` dialogs; element ref stays server-side |
| `/api/file-picker` | POST | `{"action":"accept","id":"fd-1","files":["C:\\path\\a.txt"]}` calls BiDi `input.setFiles`, removes pending on success → `{"ok":true,"accepted":true,"id","context","files":[...]}`; `{"action":"dismiss","id":"fd-1"}` removes pending locally → `{"ok":true,"dismissed":true,"id"}`; unknown id → `ok:false` |
| `/api/permission` | GET | `{"ok":true,"count":N,"rules":[{"origin","permission","state":"granted"\|"denied"}]}` (prompt rules are not stored) |
| `/api/permission` | POST | `{"action":"set","origin":"https://example.com","permission":"geolocation","state":"granted"\|"denied"\|"prompt"}` calls BiDi `permissions.setPermission` (`descriptor:{name:permission}`), persists granted/denied in `permissions.json`, removes the rule for `prompt` → `{"ok":true,"rule":{"origin","permission","state"}}`; engine/descriptor/origin failure → `{"ok":false,"error":"..."}` with local store unchanged |

Error responses for the bridge endpoints are HTTP 200 with
`{"ok": false, "error": "..."}`; malformed JSON returns 400. Requests must use
a localhost `Host`; POST body requests must be `application/json` and
same-origin (or have no `Origin`).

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
`tests/cross.spec.ts` tests the offline `file://` shell fallback.

## Honest limits

- Requires an installed recent Mozilla Firefox with WebDriver BiDi support.
  No bundled browser, no WebView2 fallback, no Zen. Tested with Firefox 162.0.2.
  Auto-detection covers common Windows install paths; otherwise set
  `engine_path`.
- Two Firefox processes run: a normal host window with hidden Firefox chrome
  and a headless content engine. The host window keeps its Cross icon, title
  and taskbar identity; Firefox internals still exist in Task Manager and
  crash/update surfaces, and cross runs a light branding loop every 150 ms
  because Firefox can reset the title and icon on navigation.
- Pages are polled screenshots, not a native compositor. Display latency is
  about one frame poll (~600 ms); video, animation and smooth scrolling are
  not real-time.
- Engine chrome UI — tooltips, native menus, file pickers, permission prompts,
  dialogs and downloads UI — is not visible in the shell pane.
- Pointer input is click-only; drag and text selection are not forwarded.
  Keyboard input forwards key press/release pairs; IME composition is ignored.
  Shell shortcuts require the hidden-chrome host window to have focus.
- `remote_debugging_port` can serve one local engine. A second launch fails
  while that port is in use.
- Live engine tabs restore from `session.json` on the next GUI start when
  `restore_session_on_start` is true and no `--url` is given. Only tabs, titles
  and URLs are saved (no active-tab selection, scroll position or form state),
  and `about:blank` tabs are skipped when snapshotting. `cross tab ...`,
  `workspace ...` and `session ...` CLI commands still edit `state.json` /
  `workspaces.json` bookkeeping only; they do not control live tabs.
- `confirm_before_quit` is owned by the shell: it can only confirm closes that
  go through the shell's close button/UI. A direct OS window X close cannot be
  intercepted for confirmation, but the engine tab snapshot on quit still runs
  after the host window disappears.
- Shell workspaces, split layout and added tabs live for the session only.
  Workspace suspend is driven by the shell, which sends the workspace's live
  engine context ids to `/api/suspend`; the server has no workspace membership
  of its own, and a workspace disappears from `suspended.json` once fully
  resumed.
- History, bookmarks, downloads and pin/mute flags persist as local JSON via
  the bridge API; downloads are recorded list entries (not engine download
  control), mute is a synced tab flag only, and load progress is the boolean
  `loading` state from BiDi load events (no numeric percentage).
- Omnibox suggestions come only from local bookmarks/history plus one direct
  URL or `search_template` tail suggestion; BiDi exposes no browser suggestion
  service.
- BiDi exposes no content permission prompt events. `/api/permission` is a
  rule/decision API (`granted`/`denied`/`prompt`) that sets rules through
  `permissions.setPermission` and persists granted/denied rules; the shell
  cannot show a live permission-prompt queue.
- File picker plumbing only sees file-input dialogs reported by BiDi
  `input.fileDialogOpened`. Native OS picker windows cannot be captured or
  displayed in the shell pane, and BiDi has no native cancel, so `dismiss`
  drops the pending dialog locally. `accept` forwards paths to
  `input.setFiles`; Firefox enforces file existence and `multiple`.
- `cross serve` dev mode opens the shell in your default browser, not in the
  hide-chrome host window. Its page rendering has the same screenshot/input
  limits.
