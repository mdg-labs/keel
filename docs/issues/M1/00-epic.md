---
id: M1
title: M1 – Core
type: epic
areas: []
risk: false
milestone: M1 – Core
parent: null
blocked_by: []
---

## Original report

From `docs/roadmap.md` and the kickoff brief:

> **M1 – Core:** workspace, project, task, status workflow, custom field schema (types, validation,
> migrations), CRDT store with SQLite index, history with author, convergence tests.

Done when (roadmap): "The core can create, edit, move, delete and query workspaces, projects and
tasks through commands, with history, a rebuildable index and passing convergence tests."

## Summary

Builds the Rust core: domain model, CRDT document and persistence, migrations, the command layer
(the single write path), the SQLite index with queries and search, history with authors, merge
normalization and property-based convergence tests, and makes the core reachable from the desktop
app through generated commands.

## Design references

`ARCHITECTURE.md` §2–§5; ADR-0002, ADR-0003, ADR-0004, ADR-0005, ADR-0006, ADR-0014;
`docs/open-questions.md` Q6–Q8, Q11–Q13; `CLAUDE.md` (invariants, risk review).

## Goal

Every capability the UI (M2), CLI and MCP server (M3) will need exists as a tested core command or
query: a workspace can be created and reopened, projects and tasks created, edited, moved,
reordered, deleted and restored, statuses and custom fields defined and used, items filtered,
sorted and searched, and each change shows its author in history; replicas that edit concurrently
converge to the same state and the same query results.

## Product rules

- Every write is a `keel-core` command with an author context; nothing writes around it.
- Every crate under `crates/keel-domain`, `keel-store`, `keel-index` and `keel-core` is a risk
  path: core-level tests, Opus verification, never bundled.
- Sync-readiness rules from ADR-0005 apply to every entity.
- Every document schema change comes with a migration and a test.

## Out of scope

- UI views (M2), CLI and MCP server (M3), Gantt/Calendar and dependencies (M4), import/export and
  backup (M5), sync transport (M6).
