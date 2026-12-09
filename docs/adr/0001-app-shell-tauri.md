# ADR-0001: App shell: Tauri 2, Rust core, React + TypeScript

- Status: accepted
- Date: 2026-12-09

## Context

Keel is a desktop app for Windows first, with Linux and macOS as nice-to-haves. It needs a native,
fast, crash-safe data core and a modern web-based UI. Agents need the same core from a CLI and an
MCP server ([ADR-0012](0012-agent-access-process-model.md)), so the core must be a library, not
something living inside a UI process only.

## Decision

1. **Tauri 2** is the app shell: the system webview (WebView2 on Windows) renders the UI; Rust runs
   the backend. Pinned to the 2.x line (`tauri` 2.13.x, `@tauri-apps/cli` and `@tauri-apps/api`
   2.13.x as of 2026-12-09).
2. The **domain, storage and command logic live in plain Rust library crates** (`keel-domain`,
   `keel-store`, `keel-index`, `keel-core`) with no Tauri dependency. The Tauri crate
   (`apps/desktop/src-tauri`) is a thin adapter.
3. The **frontend is React + TypeScript**, built with Vite (Tauri's React/TypeScript template).
4. **Windows (WebView2, MSVC toolchain) is the primary target.** CI builds and E2E-tests on Windows;
   Linux builds are kept compiling in CI so the core stays portable; macOS is not tested.
5. Development is native on Windows (see CLAUDE.md, "Windows development").

## Consequences

- The core can be tested with `cargo test` alone, without a webview.
- The CLI and MCP server link the same crates without pulling in Tauri.
- WebView2 differences from Chromium-in-Playwright are small, but real; E2E tests on Windows cover
  them ([ADR-0013](0013-testing-and-ci.md)).
- **Tauri 3 is in alpha** (3.0.0-alpha.6 on 2026-12-09). Keel stays on 2.x and plans a migration
  once 3.0 is stable; plugin versions are pinned to the 2.x line.
- Tauri requires a minimum Rust version (crate metadata: 1.92); Keel uses current stable Rust.

## Alternatives considered

- **Electron:** larger install and memory footprint, a Node backend instead of Rust, and no gain for
  a local-first core that is written in Rust anyway.
- **Native Windows UI (WinUI):** no cross-platform path and a much smaller component ecosystem for
  board/Gantt/calendar views.

## References

- Tauri 2 docs: <https://v2.tauri.app/>
- Create a project: <https://v2.tauri.app/start/create-project/>
- crates.io `tauri`: <https://crates.io/crates/tauri>
