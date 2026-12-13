# Open questions

Each question has a **recommended default** that applies until the maintainer decides. A question
closes when an ADR or the maintainer settles it; record the answer and the date here, and keep the
number.

## Decided by M0 spikes

| # | Question | Recommended default | Settled by |
|---|---|---|---|
| Q1 | Loro or Automerge? | **Decided 2026-12-09:** Loro 1.20.0, pinned `=1.20.0` ([ADR-0003](adr/0003-crdt-library.md), [spike report](spikes/crdt-library.md)). On the 10,000-item document Loro loads in 122 ms and uses 43 MB; Automerge needs 3.3 to 5.4 s (limit 1 s) and has no move operation. | ADR-0003 spike (done) |
| Q2 | Do the CLI and MCP server talk to the running app or act as their own CRDT peer? | **Decided 2026-12-09:** own peer always, no IPC channel ([ADR-0012](adr/0012-agent-access-process-model.md), [spike report](spikes/agent-process-model.md)). On the 10,000-item workspace a peer process reads in at most 293 ms (target 1 s) and writes a flushed update in at most 448 ms (target 1.5 s); peer ids are locked per process and reused only by the same person and client kind; the running app polls the other peers' logs. | ADR-0012 spike (done) |
| Q3 | Which Rust → TS binding generator? | **Decided 2026-12-09:** tauri-specta 2.0.0-rc.30, pinned `=2.0.0-rc.30` with `specta` `=2.0.0-rc.29` and `specta-typescript` `=0.0.16` ([ADR-0008](adr/0008-rust-to-typescript-types.md), [spike report](spikes/type-generation.md)). It generates a function per command, typed `Result` errors and typed events; ts-rs 12.0.1 generates types only and types `u64` as `bigint`. `bash scripts/check-bindings.sh` regenerates `bindings.gen.ts` and fails the gate when it is stale | ADR-0008 spike (done) |
| Q4 | Which Gantt library? | **Decided 2026-12-09:** DHTMLX Gantt Community, `dhtmlx-gantt` ≥ 10.0.0 (MIT; measured 10.1.1) ([ADR-0010](adr/0010-gantt-library.md), [spike report](spikes/gantt-library.md)). Both candidates passed the 1,000-task gates; SVAR React Gantt 2.8.5 lost fast drags (issue #36, 10 of 10), kept a vetoed row reorder, and took 693 ms to interactive at 5,000 tasks against DHTMLX's 74 ms. | ADR-0010 spike (done) |
| Q5 | E2E driver on Windows: `tauri-driver` + msedgedriver, or WebdriverIO `@wdio/tauri-service`? | **Decided 2026-12-09:** `@wdio/tauri-service` with its embedded provider: `tauri-plugin-wdio-webdriver`, compiled only with the shell crate's `e2e` feature, serves WebDriver from inside the app, so no msedgedriver is needed. Both are pinned to `2.0.0-next.1`, because the stable 1.x plugin cannot be resolved next to Tauri 2.13 (`gtk` 0.18 vs 0.19); raw tauri-driver stays the fallback | M0 Windows CI item (ADR-0013) |

## Product and data model

| # | Question | Recommended default |
|---|---|---|
| Q6 | Human-readable keys (`KEEL-42`) cannot be unique across replicas without coordination. Keep them? | Keep them: a per-project counter in the document; when a merge produces a duplicate, the later item by `(created_at, id)` is renumbered deterministically and the old key stays resolvable as an alias (`key_aliases` on the item). Two projects created concurrently with the same prefix are not renamed automatically: the later one is marked and a rename is offered. **State:** open; M1 implements the default. `SetProjectKeyPrefix` renames a prefix and `Query::ItemByKey` resolves a key or an alias to its item; the marker UI and the prefix dialog are deferred to #93. A duplicate key is repaired by merge normalization (`crates/keel-core/src/normalize/repair.rs`; ARCHITECTURE.md section 4.1), the old key is kept in the item's `key_aliases`, and a project with a duplicate prefix is reported by `Query::Markers` (`crates/keel-core/src/normalize/check.rs`). |
| Q7 | Are saved views and view settings synced (in the document) or device-local? | Saved views in the document (synced, attributed); transient UI state (column widths, last open view, collapsed groups) device-local. |
| Q8 | Undo: CRDT library undo or Keel's own inverse commands? | Inverse commands in the core (works the same for UI, CLI, MCP; avoids Loro UndoManager tree issues). Built in M2. |
| Q9 | Rich text editor for descriptions? | **Decided 2026-12-12:** CodeMirror 6 as a Markdown source editor (`@codemirror/view` 6.44.3, `@codemirror/lang-markdown` 6.5.3, MIT) ([ADR-0009](adr/0009-ui-stack.md) "Implementation notes", [spike report](spikes/description-editor.md)). Descriptions stay Markdown in a plain CRDT text container, so no schema migration. Load then save returned the text byte for byte for all 12 fixture files; Tiptap with Markdown rewrote all 12 (setext headings, list markers, tables, reference links, and some changes of meaning) and is ruled out. A textarea with a preview also passes but lost the undo history on an external refresh. CRLF text needs the editor's line-separator setting or normalisation in the command layer (item #77). |
| Q10 | Comments on tasks? Not in the must-have list. | Not in phase 1's must-haves; planned after M5 as entities in the document. |
| Q11 | Date handling and time zones | Start/due are date-only ISO strings; timestamps are UTC milliseconds; display in local time. |
| Q12 | FTS tokenizer for German and English text | SQLite FTS5 `unicode61 remove_diacritics 2` with prefix queries; revisit trigram for substring search if needed. **State:** open; M1 implements the default in `crates/keel-index/src/fts.rs` (`unicode61 remove_diacritics 2`, prefix indexes) and `Query::Search` (ARCHITECTURE.md section 3). |
| Q13 | Can a project switch workflows, and what happens to item statuses? | Allowed via a command that maps old status → new status explicitly. **State:** open; M1 implements the default as `Command::SetProjectWorkflow`, which takes the mapping (`crates/keel-core/src/commands/workflow.rs`). |

## Platform, tooling and process

| # | Question | Recommended default |
|---|---|---|
| Q14 | Windows code signing (SmartScreen). Azure Artifact Signing (formerly Trusted Signing) is only for individuals in the US/Canada; organizations in the EU are eligible; validation takes 1–30 business days; EV no longer gives instant SmartScreen reputation. | Sign under MDG Labs as an organization with Azure Artifact Signing if eligible; otherwise an OV certificate via `signCommand`. Decide before M5; early builds ship unsigned to the maintainer only. |
| Q15 | Updater signing key custody (losing it strands installed apps). | Generate in M5, store as a GitHub Actions secret plus an offline backup owned by the maintainer. |
| Q16 | TypeScript 7.0 (Go-native) is npm `latest`, but its programmatic API (used by typescript-eslint) is not stable until 7.1. | Start on TypeScript 6.0.x; move to 7.x when typescript-eslint supports it. |
| Q17 | Windows CI minutes on a private repo (GitHub-hosted `windows-latest`). Every landed item is a push to `dev`, so "pushes to `dev`" means every item. | **Decided 2026-12-09:** the repository is public (Q25), so GitHub-hosted minutes are free. The Windows job runs on PRs to `main`, on pushes to `dev` and on manual dispatch. |
| Q18 | Board drag-and-drop library (M2). | `@dnd-kit/core` + `sortable` (stable, used by Kaneo) unless the M2 spike finds React 19 problems; `@atlaskit/pragmatic-drag-and-drop` as alternative. |
| Q19 | Calendar view library (M4). Schedule-X v4 moved drag-and-drop to a paid tier; FullCalendar standard is MIT (premium is AGPL/commercial). | Custom month/week grid on date-fns (as Kaneo does) or FullCalendar standard; decide in M4. |
| Q20 | Keel's own license (affects which dependencies are acceptable and whether Kaneo-derived code can ship). | **Decided 2026-12-09:** MIT for everything in this repository (app, core, CLI, MCP server); see `LICENSE`. The relay server's license is decided with M6. No GPL/AGPL dependencies in the shipped app. |
| Q21 | Package manager and Node version | pnpm (latest major) and the Node LTS installed via fnm; pinned through `packageManager` and `.node-version` in `apps/desktop`. |
| Q22 | Where does the workspace data live, and is OneDrive a problem? | `%APPDATA%\Keel\workspaces\`, resolved by `keel-core` (not Tauri's identifier-based app data directory), overridable with `KEEL_DATA_DIR`; warn when the folder is inside a OneDrive/Dropbox-synced path. |
| Q23 | Telemetry and crash reporting | None in phase 1. |
| Q24 | Which milestone delivers attachments (blob store, commands, UI)? They are in the data model from M1 as a reference type only. | M5, together with backup and export, which must include the blobs. |
| Q25 | Repository visibility and CI runners. The org has self-hosted Linux runners only; the Windows build, WebView2 E2E test and installer need a Windows runner. | **Decided 2026-12-09:** the repository is public and all of CI runs on GitHub-hosted runners (`ubuntu-latest`, `windows-latest`), which are free for public repositories. Self-hosted runners never run pull-request code of this repository. |
