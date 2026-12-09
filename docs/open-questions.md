# Open questions

Each question has a **recommended default** that applies until the maintainer decides. A question
closes when an ADR or the maintainer settles it; record the answer and the date here, and keep the
number.

## Decided by M0 spikes

| # | Question | Recommended default | Settled by |
|---|---|---|---|
| Q1 | Loro or Automerge? | Loro (native movable tree; Automerge has no move op) | ADR-0003 spike |
| Q2 | Do the CLI and MCP server talk to the running app or act as their own CRDT peer? | Hybrid: IPC to the app when it runs, own peer otherwise | ADR-0012 spike |
| Q3 | Which Rust → TS binding generator? | tauri-specta 2 RC, pinned exactly; ts-rs as fallback | ADR-0008 spike |
| Q4 | Which Gantt library? | SVAR React Gantt (MIT ≥ 2.4.3); DHTMLX Community ≥ 10.0.0 as alternative | ADR-0010 spike |
| Q5 | E2E driver on Windows: `tauri-driver` + msedgedriver, or WebdriverIO `@wdio/tauri-service`? | `@wdio/tauri-service` (keeps Edge driver in sync); raw tauri-driver if it adds friction | M0 Windows CI item |

## Product and data model

| # | Question | Recommended default |
|---|---|---|
| Q6 | Human-readable keys (`KEEL-42`) cannot be unique across replicas without coordination. Keep them? | Keep them: a per-project counter in the document; when a merge produces a duplicate, the later item (by CRDT order) is renumbered deterministically and the old key stays resolvable as an alias. |
| Q7 | Are saved views and view settings synced (in the document) or device-local? | Saved views in the document (synced, attributed); transient UI state (column widths, last open view, collapsed groups) device-local. |
| Q8 | Undo: CRDT library undo or Keel's own inverse commands? | Inverse commands in the core (works the same for UI, CLI, MCP; avoids Loro UndoManager tree issues). |
| Q9 | Rich text editor for descriptions? | Decide in M2; Tiptap/ProseMirror over the CRDT text container is the default candidate (Loro has a ProseMirror binding). |
| Q10 | Comments on tasks? Not in the must-have list. | Not in M1/M2; add in a later milestone as entities in the document. |
| Q11 | Date handling and time zones | Start/due are date-only ISO strings; timestamps are UTC milliseconds; display in local time. |
| Q12 | FTS tokenizer for German and English text | SQLite FTS5 `unicode61 remove_diacritics 2` with prefix queries; revisit trigram for substring search if needed. |
| Q13 | Can a project switch workflows, and what happens to item statuses? | Allowed via a command that maps old status → new status explicitly. |

## Platform, tooling and process

| # | Question | Recommended default |
|---|---|---|
| Q14 | Windows code signing (SmartScreen). Azure Artifact Signing (formerly Trusted Signing) is only for individuals in the US/Canada; organizations in the EU are eligible; validation takes 1–30 business days; EV no longer gives instant SmartScreen reputation. | Sign under MDG Labs as an organization with Azure Artifact Signing if eligible; otherwise an OV certificate via `signCommand`. Decide before M5; early builds ship unsigned to the maintainer only. |
| Q15 | Updater signing key custody (losing it strands installed apps). | Generate in M5, store as a GitHub Actions secret plus an offline backup owned by the maintainer. |
| Q16 | TypeScript 7.0 (Go-native) is npm `latest`, but its programmatic API (used by typescript-eslint) is not stable until 7.1. | Start on TypeScript 6.0.x; move to 7.x when typescript-eslint supports it. |
| Q17 | Windows CI minutes on a private repo (GitHub-hosted `windows-latest`). | Windows job on PRs to `main`, pushes to `dev`, and manual dispatch; not on every unit commit. |
| Q18 | Board drag-and-drop library (M2). | `@dnd-kit/core` + `sortable` (stable, used by Kaneo) unless the M2 spike finds React 19 problems; `@atlaskit/pragmatic-drag-and-drop` as alternative. |
| Q19 | Calendar view library (M4). Schedule-X v4 moved drag-and-drop to a paid tier; FullCalendar standard is MIT (premium is AGPL/commercial). | Custom month/week grid on date-fns (as Kaneo does) or FullCalendar standard; decide in M4. |
| Q20 | Keel's own license (affects which dependencies are acceptable and whether Kaneo-derived code can ship). | No GPL/AGPL dependencies in the shipped app regardless; the maintainer chooses the license before the first public release. |
| Q21 | Package manager and Node version | pnpm (latest major) and the Node LTS installed via fnm; pinned through `packageManager` and `.node-version` in `apps/desktop`. |
| Q22 | Where does the workspace data live, and is OneDrive a problem? | `%APPDATA%\Keel\workspaces\`; warn when the folder is inside a OneDrive/Dropbox-synced path. |
| Q23 | Telemetry and crash reporting | None in phase 1. |
