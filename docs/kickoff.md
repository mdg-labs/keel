# Kickoff prompt for Claude Code – project setup

You are laying the foundation for **Keel**: a local-first project management desktop app (Jira/Linear-like) for Windows. In this phase you write **no product code**. You only write the architecture and planning documents and the issues for M0 and M1. The decisions below have already been made. Adopt them and do not change them silently. If you think something is wrong, record it as an open question.

## How to work

1. Check current versions and APIs (Tauri, Loro, Automerge, Base UI, coss ui, SVAR Gantt, etc.) against the official docs or the web. Do not invent APIs, versions or commands. Anything you cannot verify is marked as an **open question**.
2. Write the documents (see "Deliverables"), commit them on a branch and **then stop**. Summarize for me what you created and which questions are open.
3. Only after my OK do you create the issues on GitHub. Follow the issue format that `/orchestrate` from `mdg-labs/skills` expects: read the skill and agent files first so the executor and verifier can work with them.
4. Everything in the repo (README, ARCHITECTURE, ADRs, issues, code comments) is written in **English**.

## Product goal

- **Phase 1 (target through M5):** a solid project management tool for one person, 100% local, no account, no server.
- **Must-have features:** a modern UI with Board, List, Gantt and Calendar views. Plus custom fields, status workflows, filters and saved views, search, keyboard-driven use, history.
- **Agent access:** a CLI and an MCP server so Claude or Claude Code can read, create and edit projects and tasks.
- **Later:** sync via a "dumb" sync server, first between the user's own devices, then for teams. Optionally, at some point, LAN or P2P sync as an additional transport. The data layer is designed for this **from day one**.

## Fixed architecture decisions (document each as an ADR)

1. **App shell:** Tauri 2. Rust core crate(s) for domain, storage and commands. Frontend in React and TypeScript. The primary target is Windows (WebView2); Linux and macOS are nice-to-have.
2. **Local-first data layer:** The source of truth is a CRDT document (Loro **or** Automerge; decided by a spike in M0, ADR status "proposed"). SQLite is only an **index that can be rebuilt at any time**, used for queries, filters and search.
3. **Single write path:** Every change goes through the command layer in the core. The UI (via Tauri commands), the CLI and MCP all call the same commands. Nothing writes to the database directly from the UI, CLI or MCP.
4. **Sync readiness from day one:**
   - IDs are UUIDv7 or ULID, never autoincrement.
   - Every change carries an author ID. Humans and agents have their own identities, e.g. "Claude via MCP".
   - Ordering uses a movable list or fractional indexing, no integer positions.
   - Deletion is a tombstone or soft delete.
   - The schema version lives in the document; migrations are explicit.
   - Attachments are content-addressed and stored separately from the CRDT.
   - People are their own entities (assignee = person), even in single-user mode.
   - The hierarchy (project > epic > task > subtask) is a movable tree.
5. **Convergence tests from M1:** Modify two or more replicas locally in parallel, merge them and check that all end up in the same state (property-based tests).
6. **Later sync strategy:** a dumb relay/mailbox server that only stores and forwards CRDT updates. It has no business logic, optionally uses end-to-end encryption (the server only sees blobs and checks signatures and membership), and is self-hostable as a Docker image. The app must work fully without the server.
7. **UI stack:** Tailwind v4, components from **coss ui** (built on Base UI). No Radix, no second component library. Bring the coss agent skill and coss's `llms.txt` into the repo or the CLAUDE.md (verify how to obtain them).
8. **Gantt:** The candidate is SVAR React Gantt (MIT core). Alternatives for the spike are Frappe Gantt and gantt-task-react, plus DHTMLX Gantt if the license fits (sources conflict: MIT community edition vs. GPLv2, please clarify). Criteria: license, dependencies, drag and drop, performance from about 1,000 tasks, theming that matches coss including dark mode.
9. **Visual reference:** Kaneo (github.com/usekaneo/kaneo, MIT). Its layout, navigation and board/task views may serve as a template. Code taken from it gets a provenance and license notice. Kaneo's data layer (server, Postgres) is **not** adopted.
10. **Agent access:** A CLI and a stdio MCP server in the same repo, both on the same core. Open question for an ADR: does the MCP server talk to the running app (local API, named pipe), or is it a peer of its own that merges via the CRDT? Lay out both options with pros and cons.

## Invariants for CLAUDE.md (binding for all later executor agents)

- Every change goes through core commands. Nothing writes around the core.
- The UI never accesses storage or the database directly.
- TypeScript types for the Tauri commands are generated from Rust, not maintained by hand (pick the tool in a spike).
- Use only coss / Base UI primitives. Before building any new component, check the coss catalog first.
- No new dependency without a justification in the PR.
- Every schema change gets a migration and a test.
- Code from Kaneo or other sources gets a provenance and license notice.
- Risk paths (see below) need tests at the core level and are verified with Opus.

## Risk paths (verifier: Opus)

Core domain, storage (CRDT and SQLite index), schema migrations, convergence/merge logic, the command layer, MCP and CLI write tools, and later the sync protocol, crypto and permissions. UI components without data logic are verified by Sonnet.

## Development & CI

- Development happens natively on Windows. The repo does **not** live in OneDrive.
- CI: core tests, Clippy and frontend tests on Linux (fast). Build, E2E tests and the installer on a Windows runner, because the real WebView2 runs there.
- E2E tests against the real app with Tauri WebDriver, as far as it is supported on Windows (verify). In addition, component and screenshot tests in the browser with mocked commands.
- Releases: a signed Windows installer and auto-update come in M5. Note code signing as an open question now, because of SmartScreen warnings.

## Milestones (in `docs/roadmap.md`)

- **M0 – Foundation:** repo structure, CI, documents, spikes (CRDT library including performance at about 10,000 tasks, Gantt library, Tauri + coss setup with design tokens, Rust → TS type generation, process model for MCP). Each spike ends with an ADR.
- **M1 – Core:** workspace, project, task, status workflow, custom field schema (types, validation, migrations), CRDT store with SQLite index, history with author, convergence tests.
- **M2 – UI basics:** list, board, task detail, custom field editor, filters and saved views, search, keyboard navigation.
- **M3 – Agent access:** CLI and MCP server.
- **M4 – Calendar and Gantt** with dependencies.
- **M5 – Production readiness:** backup and export, import (CSV, possibly Jira), installer, auto-update, code signing.
- **M6 – Sync between the user's own devices** via the sync server.
- **M7 – Multi-user:** membership, roles, invitations, revoking access.

## Deliverables in this phase

- `README.md` (short: vision, status, stack)
- `ARCHITECTURE.md` (layers, data flow, data model sketch, sync readiness, agent access; Mermaid diagrams welcome)
- `CLAUDE.md` (invariants, repo conventions, test commands, risk paths, reference to the coss skill)
- `docs/adr/0001-…` through roughly `0010-…` (one decision per file; status "accepted", or "proposed" where it depends on a spike)
- `docs/roadmap.md`
- `docs/issues/M0/*.md` and `docs/issues/M1/*.md`: small issues with **verifiable acceptance criteria** (e.g. "test X exists and passes"), dependencies between issues, and labels (`risk-path`, `spike`, `ui`, `core`, `ci`, `docs`)
- A list of open questions, either at the end of `ARCHITECTURE.md` or in its own file

Then: summarize, list the open questions, and **wait for my OK**.
