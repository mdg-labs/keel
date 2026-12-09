---
id: M0
title: M0 – Foundation
type: epic
areas: []
risk: false
milestone: M0 – Foundation
parent: null
blocked_by: []
---

## Original report

From `docs/roadmap.md` and the kickoff brief:

> **M0 – Foundation:** repo structure, CI, documents, spikes (CRDT library including performance at
> about 10,000 tasks, Gantt library, Tauri + coss setup with design tokens, Rust → TS type
> generation, process model for MCP). Each spike ends with an ADR.

Done when (roadmap): "The repo builds and tests on Linux and Windows CI, the app shell starts with
the coss UI theme, and every spike has an accepted ADR."

## Summary

Lays the foundation every later milestone builds on: the Cargo workspace and Tauri app skeleton, CI
on Linux and Windows, and five spikes that turn the `proposed` ADRs into `accepted` ones.

## Design references

`ARCHITECTURE.md`; ADR-0001, ADR-0003, ADR-0008, ADR-0009, ADR-0010, ADR-0012, ADR-0013,
ADR-0014; `docs/open-questions.md` Q1–Q5; `CLAUDE.md` (invariants, Windows development).

## Goal

A developer (or agent) clones the repo on Windows, runs one gate command, and gets a green build of
the core crates and the desktop app; CI proves the same on Linux and Windows; the CRDT library, the
Gantt library, the binding generator and the agent process model are decided and recorded.

## Product rules

- Spike code lives in `spikes/<name>/` and is not part of the product build; spike reports live in
  `docs/spikes/<name>.md` and update the ADR they settle. Two spikes also leave product setup
  behind, because the setup is what they prove: the coss ui setup (theme and components in
  `apps/desktop`) and the binding generation (the generator wired into the shell crate and the
  gate).
- Everything must run natively on Windows (Git Bash for scripts) and on the Linux CI runners.
- No product features in M0: scaffolds contain only what the next milestone needs to start.

## Out of scope

- Domain model, storage and commands (M1).
- Any user-facing view beyond an empty, themed app shell (M2).
- Code signing, installer signing and auto-update (M5; see Q14, Q15).
