# ADR-0008: Rust → TypeScript type generation for commands

- Status: proposed
- Date: 2026-12-09
- Settled by: M0 spike "Choose Rust-to-TypeScript binding generation" (`docs/issues/M0/09-spike-type-generation.md`)

## Context

The UI calls core commands through Tauri commands. Hand-written TypeScript types drift from the
Rust types silently; CLAUDE.md therefore requires generated types. We want typed **command
bindings** (function per command, typed arguments, typed result and error), not only type
declarations, plus typed events for change notifications.

Options as of 2026-12-09:

| Option | What it generates | Status |
|---|---|---|
| `tauri-specta` 2.0.0-rc.30 (+ `specta` 2.0.0-rc.29, `specta-typescript` 0.0.16) | Typed command bindings and typed events | **Release candidate** for a long time; README pins an exact `=` version; needs Tauri ≥ 2.13 for command discovery; specta crates require Rust 1.95 |
| `ts-rs` 12.0.1 | Type declarations only (`#[ts(export)]`, written during `cargo test`) | Stable, MIT; command wrappers would be hand-written (thin, but by hand) |
| `taurpc` 0.8.2 | Typed proxy for commands, events, channels | Small project; pins an older specta RC (rc.25), so it cannot be combined with current tauri-specta |
| `tauri` crate `specta` feature | Exists in the crate's feature list | Purpose not verified |

## Decision (proposed)

Prefer **tauri-specta** (pinned exactly, upgraded deliberately) because it generates the command
layer itself, so the "no hand-maintained types" rule covers function signatures too. Fall back to
**ts-rs** plus a small generated-or-checked wrapper if the spike finds tauri-specta's RC churn or
its handling of Keel's command enums (tagged enums, `Result` errors, `u64`/`i64`, UUIDs, dates)
unacceptable.

The spike must show, for the chosen tool:

- bindings for a tagged command enum, a `Result<T, KeelError>` error type, UUID, timestamps and
  optional fields, with sensible TypeScript output (no `any`);
- typed events from Rust to the UI;
- a check that fails CI when `apps/desktop/src/lib/bindings.gen.ts` is stale;
- generation works on Windows and in Linux CI.

## Consequences

- `apps/desktop/src/lib/bindings.gen.ts` is generated, committed, excluded from review counts and
  checked in CI.
- Command and query payload types live in Rust only; the frontend imports them.
- An exact version pin on an RC dependency is a maintenance cost the ADR accepts consciously.

## References

- tauri-specta: <https://github.com/specta-rs/tauri-specta>, <https://crates.io/crates/tauri-specta>
- specta: <https://crates.io/crates/specta>
- ts-rs: <https://github.com/Aleph-Alpha/ts-rs>
- TauRPC: <https://github.com/MatsDK/TauRPC>
