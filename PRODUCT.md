# Product

<!-- impeccable:product-schema 1 -->

## Platform

Windows desktop (Rust executable; plain Gecko via an installed Mozilla Firefox runtime).

## Users

A Windows user who wants a small browser shell they control: cross's own chrome, tabs, workspaces, split view and settings, with rendering and networking handled by plain Gecko (Mozilla Firefox). [inferred from README and CLI/GUI surface]

## Product Purpose

cross is a Rust browser. `cross.exe` opens a Gecko-hosted shell window with hidden Firefox chrome and paints live pages from a headless Firefox engine. The user gets cross's own vertical tabs, workspaces, split view, command palette, settings dialog and TOML preferences while plain Gecko does rendering and input. Success = a requested URL loads from the Firefox engine into cross's shell, address-bar navigation updates the engine page, and shell tabs stay in sync with engine tabs. It does not use Zen, WebView2, `wry` or `tao`.

## Positioning

A plain-Gecko browser shell with its own UI and a WebDriver BiDi bridge to Mozilla Firefox. No bundled browser, no WebView2 runtime and no Zen dependency. `cross serve` remains a developer mode that serves the same shell and API to a regular browser for testing.

## Operating Context

Windows desktop. No-argument `cross.exe`, `cross gui [--url <text>]` and `cross open <text>` open the hide-chrome Firefox host at `home_url` or the requested URL. `cross settings|tab|workspace|session` edit local files; `cross serve` serves the shell/API on a local port.

## Capabilities and Settings and Constraints

Settings (15): `engine_path`, `profile_dir`, `remote_debugging_port`, `search_template`, `home_url`, `theme_mode`, `theme_accent`, `compact_mode`, `font_size`, `vertical_tabs`, `workspaces_enabled`, `show_tab_previews`, `restore_session_on_start`, `confirm_before_quit`, `override_page_shortcuts`.

Live settings: `engine_path`, `profile_dir`, `remote_debugging_port` and `home_url` configure launch; `search_template` resolves search input; `theme_accent` and `override_page_shortcuts` are applied by the shell. The others are stored only.

Confirmed constraints: needs an installed recent Mozilla Firefox with WebDriver BiDi; `zen.exe` is rejected. Two Firefox processes run (headless engine plus a normal host window with hidden chrome via profile `userChrome.css`). Pages are polled PNG screenshots (~350 ms poll), not a native compositor; browser chrome dialogs/tooltips/menus are not visible. Pointer input is click-only; IME composition is ignored. Live tabs are engine-owned and not restored across launches. Shell workspaces/splits are session-only. `cross tab/workspace/session` edit `state.json`/`workspaces.json` bookkeeping only. `remote_debugging_port` serves one local engine. [documented in README limits]

## Brand Commitments

Name: `Cross`. Icon: `assets/cross.ico` (existing artwork, filename renamed); warm cookie-orange default accent `#e6a35a` (stored in `theme_accent`; the shell may use `AccentColor` from local settings). Voice: terse and honest about limits. No accounts, no telemetry.

## Evidence on Hand

`README.md` (architecture, commands, API table, build/test, honest limits), `src/main.rs` (Gecko lookup, hidden-chrome host and engine launch), `src/engine.rs` (BiDi client and prefs), `src/server.rs` (HTTP bridge), `cross-shell.html` (shell UI and served-mode engine bridge), `assets/cross.ico`, `Cargo.toml`. No testimonials, metrics or marketing assets exist; do not fabricate any.

## Product Principles

1. Plain Gecko: Mozilla Firefox renders and handles input; no Zen, WebView2, `wry` or `tao`.
2. Own shell: cross keeps its tabs, workspaces, split view, palette and settings UI.
3. Honest limits: README and UI claims match what the code does.
4. Local-first: settings live in `settings.toml`; profiles stay under `%LOCALAPPDATA%\cross`.
5. Small surface: Rust handles CLI, launch and the HTTP/BiDi bridge; UI is one embedded HTML file.

## Accessibility & Inclusion

The shell uses labelled buttons/tabs, role attributes, focus traps for dialogs and keyboard paths for palette/settings/tab controls. No formal accessibility audit has been done. [inferred: none documented]
