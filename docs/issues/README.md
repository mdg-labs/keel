# Issue drafts

Drafts of the GitHub issues for M0 and M1. Each file became one issue in `mdg-labs/keel` on
2026-12-09, in the format the vendored workflow expects (`.claude/skills/triage/
templates/item-shapes.md`, readiness checked by `.claude/scripts/issue-readiness.sh`). The files
stay as the planning record and keep their local ids (`M0-07`); **GitHub is the live source**, and
the tables below map each issue number to its draft.

## File format

Each file has YAML front matter (used only to create the issue) and the issue body below it:

```markdown
---
id: M0-07                    # local id; the tables below give its GitHub number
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

| Issue | Title | Type | Areas | Risk | Blocked by | Draft |
|---|---|---|---|---|---|---|
| #1 | M0 – Foundation (epic) | epic | – | – | – | [M0](M0/00-epic.md) |
| #9 | Scaffold the Cargo workspace and core crate skeletons | chore | core | yes | – | [M0-01](M0/01-scaffold-cargo-workspace.md) |
| #10 | Scaffold the Tauri 2 desktop app with React and TypeScript | chore | app, ui | – | #9 | [M0-02](M0/02-scaffold-tauri-app.md) |
| #11 | Add the gate script and the Linux CI workflow | chore | ci | – | #9, #10 | [M0-03](M0/03-gate-and-linux-ci.md) |
| #12 | Add the Windows CI job with build, E2E smoke test and installer | chore | ci | – | #11 | [M0-04](M0/04-windows-ci.md) |
| #13 | Enforce the adapter dependency rule and the license policy in CI | chore | ci | – | #11 | [M0-05](M0/05-dependency-rule-and-license-ci.md) |
| #14 | Set up coss ui, design tokens and dark mode in the app | spike | ui | – | #10 | [M0-06](M0/06-spike-coss-setup.md) |
| #15 | Choose the CRDT library: Loro vs Automerge | spike | core | yes | – | [M0-07](M0/07-spike-crdt-library.md) |
| #16 | Choose the Gantt library | spike | ui | – | #14 | [M0-08](M0/08-spike-gantt-library.md) |
| #17 | Choose Rust-to-TypeScript binding generation | spike | app | – | #10 | [M0-09](M0/09-spike-type-generation.md) |
| #18 | Decide the process model for the CLI and MCP server | spike | agent, core | yes | #15 | [M0-10](M0/10-spike-agent-process-model.md) |
| #19 | Document the Windows development setup | docs | docs | – | #11, #13 | [M0-11](M0/11-windows-dev-setup-docs.md) |

## M1 – Core

| Issue | Title | Type | Areas | Risk | Blocked by | Draft |
|---|---|---|---|---|---|---|
| #2 | M1 – Core (epic) | epic | – | – | – | [M1](M1/00-epic.md) |
| #20 | Add IDs, clock and author context to the domain | feat | core | yes | #9 | [M1-01](M1/01-ids-clock-author-context.md) |
| #21 | Model workspaces, people, projects and the item hierarchy | feat | core | yes | #20 | [M1-02](M1/02-workspace-people-projects-hierarchy.md) |
| #22 | Model status workflows with categories and transitions | feat | core | yes | #20 | [M1-03](M1/03-status-workflows.md) |
| #23 | Model custom field definitions and value validation | feat | core | yes | #20 | [M1-04](M1/04-custom-field-schema.md) |
| #24 | Map the domain model to the CRDT document | feat | core | yes | #15, #21, #22, #23 | [M1-05](M1/05-crdt-document-mapping.md) |
| #25 | Persist workspaces as snapshots and per-peer update logs | feat | core | yes | #18, #24 | [M1-06](M1/06-persistence-snapshots-update-logs.md) |
| #26 | Version the document schema and add explicit migrations | feat | core | yes | #24 | [M1-07](M1/07-schema-versioning-migrations.md) |
| #27 | Add the command layer with one CRDT commit per command | feat | core | yes | #25, #26 | [M1-08](M1/08-command-layer.md) |
| #28 | Add workspace, person and project commands | feat | core | yes | #27 | [M1-09](M1/09-workspace-person-project-commands.md) |
| #29 | Add item commands: create, edit, move, reorder, delete, restore | feat | core | yes | #27, #28 | [M1-10](M1/10-item-commands.md) |
| #30 | Add workflow commands | feat | core | yes | #27, #28, #29 | [M1-11](M1/11-workflow-commands.md) |
| #31 | Build the SQLite index with full rebuild from the document | feat | core | yes | #24 | [M1-12](M1/12-sqlite-index-rebuild.md) |
| #32 | Update the index incrementally after each command | feat | core | yes | #27, #30, #31, #38 | [M1-13](M1/13-incremental-index-update.md) |
| #33 | Query items with filters, sorting and pagination | feat | core | yes | #32 | [M1-14](M1/14-query-filter-sort.md) |
| #34 | Derive per-entity history with authors from the CRDT log | feat | core | yes | #27, #31, #32 | [M1-15](M1/15-history-with-authors.md) |
| #35 | Normalize states produced by concurrent merges | feat | core | yes | #28, #29, #30, #33, #34, #38 | [M1-16](M1/16-merge-normalization.md) |
| #36 | Add property-based convergence tests across replicas | chore | core | yes | #33, #34, #35, #39 | [M1-17](M1/17-convergence-tests.md) |
| #37 | Open a workspace in the desktop app through generated commands | feat | app, ui | – | #12, #17, #33 | [M1-18](M1/18-desktop-app-core-wiring.md) |
| #38 | Add custom field commands | feat | core | yes | #27, #28, #29 | [M1-19](M1/19-custom-field-commands.md) |
| #39 | Search items with full-text search | feat | core | yes | #33 | [M1-20](M1/20-full-text-search.md) |

## M2 to M7

One epic each, seeded from `docs/roadmap.md`. Their items are planned when the milestone before
is close to done.

| Issue | Epic |
|---|---|
| #3 | M2 – UI basics |
| #4 | M3 – Agent access |
| #5 | M4 – Calendar & Gantt |
| #6 | M5 – Production readiness |
| #7 | M6 – Personal sync |
| #8 | M7 – Multi-user |
