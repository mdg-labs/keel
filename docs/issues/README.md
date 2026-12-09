# Issue drafts

Drafts of the GitHub issues for M0 and M1. After the maintainer approves them, each file becomes one
issue in `mdg-labs/keel`, in the format the vendored workflow expects (`.claude/skills/triage/
templates/item-shapes.md`, readiness checked by `.claude/scripts/issue-readiness.sh`). The files
stay as the planning record; GitHub is the live source once the issues exist.

## File format

Each file has YAML front matter (used only to create the issue) and the issue body below it:

```markdown
---
id: M0-07                    # local id, used for dependencies until GitHub numbers exist
title: Choose the CRDT library: Loro vs Automerge
type: spike                  # exactly one of feat, bug, chore, docs, spike
areas: [core]                # area:* labels
risk: true                   # adds the risk-path label
milestone: M0 – Foundation
parent: M0                   # the epic
blocked_by: [M0-01]          # native blocked-by links, never prose
---

## Original report
…
```

Body sections, in order (optional ones left out when empty): `## Original report`, `## Summary`,
`## Design references`, `## Current state`, `## Proposed approach`, `## Constraints`,
`## Acceptance criteria`, `## Out of scope`, `## Open questions`, `## Scope hint`.

- **Original report** quotes the planning text the item comes from (the kickoff brief, the roadmap
  or an ADR), verbatim.
- **Acceptance criteria** are checkable: a test or command that exists and passes, a file that
  exists with given content, a measured number against a threshold. Feature items carry a
  `Reachable via:` criterion; risk items name the failure scenario their test reproduces; spikes
  name what is measured, the pass/kill criterion and the ADR they settle.
- **Scope hint** names paths, the size estimate and `Expected files: <N> reviewable (…)`.

## Labels

- Type: `feat`, `bug`, `chore`, `docs`, `spike`.
- Area: `area:core`, `area:app`, `area:ui`, `area:agent`, `area:ci`, `area:docs`.
- `risk-path` for risk paths (also implied by `riskPaths` in `.claude/workflow.json`).
- `epic` for the milestone epics. Status labels are set by the workflow, never by hand.

## M0 – Foundation

| ID | Title | Type | Areas | Risk | Blocked by |
|---|---|---|---|---|---|
| M0 | M0 – Foundation (epic) | epic | – | – | – |
| M0-01 | Scaffold the Cargo workspace and core crate skeletons | chore | core | yes | – |
| M0-02 | Scaffold the Tauri 2 desktop app with React and TypeScript | chore | app, ui | – | M0-01 |
| M0-03 | Add the gate script and the Linux CI workflow | chore | ci | – | M0-01, M0-02 |
| M0-04 | Add the Windows CI job with build, E2E smoke test and installer | chore | ci | – | M0-03 |
| M0-05 | Enforce the adapter dependency rule and the license policy in CI | chore | ci | – | M0-03 |
| M0-06 | Set up coss ui, design tokens and dark mode in the app | spike | ui | – | M0-02 |
| M0-07 | Choose the CRDT library: Loro vs Automerge | spike | core | yes | – |
| M0-08 | Choose the Gantt library | spike | ui | – | M0-06 |
| M0-09 | Choose Rust-to-TypeScript binding generation | spike | app | – | M0-02 |
| M0-10 | Decide the process model for the CLI and MCP server | spike | agent, core | yes | M0-07 |
| M0-11 | Document the Windows development setup | docs | docs | – | M0-03, M0-05 |

## M1 – Core

| ID | Title | Type | Areas | Risk | Blocked by |
|---|---|---|---|---|---|
| M1 | M1 – Core (epic) | epic | – | – | – |
| M1-01 | Add IDs, clock and author context to the domain | feat | core | yes | M0-01 |
| M1-02 | Model workspaces, people, projects and the item hierarchy | feat | core | yes | M1-01 |
| M1-03 | Model status workflows with categories and transitions | feat | core | yes | M1-01 |
| M1-04 | Model custom field definitions and value validation | feat | core | yes | M1-01 |
| M1-05 | Map the domain model to the CRDT document | feat | core | yes | M0-07, M1-02, M1-03, M1-04 |
| M1-06 | Persist workspaces as snapshots and per-peer update logs | feat | core | yes | M1-05, M0-10 |
| M1-07 | Version the document schema and add explicit migrations | feat | core | yes | M1-05 |
| M1-08 | Add the command layer with one CRDT commit per command | feat | core | yes | M1-06, M1-07 |
| M1-09 | Add workspace, person and project commands | feat | core | yes | M1-08 |
| M1-10 | Add item commands: create, edit, move, reorder, delete, restore | feat | core | yes | M1-08, M1-09 |
| M1-11 | Add workflow commands | feat | core | yes | M1-08, M1-09, M1-10 |
| M1-12 | Build the SQLite index with full rebuild from the document | feat | core | yes | M1-05 |
| M1-13 | Update the index incrementally after each command | feat | core | yes | M1-08, M1-11, M1-12, M1-19 |
| M1-14 | Query items with filters, sorting and pagination | feat | core | yes | M1-13 |
| M1-15 | Derive per-entity history with authors from the CRDT log | feat | core | yes | M1-08, M1-12, M1-13 |
| M1-16 | Normalize states produced by concurrent merges | feat | core | yes | M1-09, M1-10, M1-11, M1-14, M1-15, M1-19 |
| M1-17 | Add property-based convergence tests across replicas | chore | core | yes | M1-14, M1-15, M1-16, M1-20 |
| M1-18 | Open a workspace in the desktop app through generated commands | feat | app, ui | – | M1-14, M0-04, M0-09 |
| M1-19 | Add custom field commands | feat | core | yes | M1-08, M1-09, M1-10 |
| M1-20 | Search items with full-text search | feat | core | yes | M1-14 |
