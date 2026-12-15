# ADR-0008: Rust → TypeScript type generation for commands

- Status: accepted (tauri-specta 2.0.0-rc.30, pinned `=2.0.0-rc.30`, with `specta` `=2.0.0-rc.29`
  and `specta-typescript` `=0.0.16`)
- Date: 2026-12-09
- Settled by: M0 spike "Choose Rust-to-TypeScript binding generation" (`docs/issues/M0/09-spike-type-generation.md`);
  report in [`docs/spikes/type-generation.md`](../spikes/type-generation.md), code in
  `spikes/type-generation/`

## Context

The UI calls core commands through Tauri commands. Hand-written TypeScript types drift from the
Rust types silently; CLAUDE.md therefore requires generated types. We want typed **command
bindings** (function per command, typed arguments, typed result and error), not only type
declarations, plus typed events for change notifications.

Options as of 2026-12-09:

| Option | What it generates | Status |
|---|---|---|
| `tauri-specta` 2.0.0-rc.30 (+ `specta` 2.0.0-rc.29, `specta-typescript` 0.0.16) | Typed command bindings and typed events | **Release candidate**; six RCs between 2026-03-30 and 2026-12-09; pins `specta` and its macros crate with `=` itself; needs Tauri ≥ 2.13 for command discovery; specta crates require Rust 1.95 |
| `ts-rs` 12.0.1 | Type declarations only (`#[ts(export)]`, written during `cargo test`) | Stable, MIT; command wrappers would be hand-written (thin, but by hand) |
| `taurpc` 0.8.2 | Typed proxy for commands, events, channels | Small project; pins an older specta RC (rc.25), so it cannot be combined with current tauri-specta (not tried) |
| `tauri` crate `specta` feature | Implements specta's traits for Tauri's injected command arguments (`AppHandle`, `State`, ...) | Enabled by tauri-specta itself; not a generator on its own |

The spike ran both generators on the same sample types (a tagged `Command` enum, a `Query` with a
filter struct, `KeelError`, UUIDv7 IDs, `chrono` timestamps, `Option` fields, `u64` counters, an
event payload). tauri-specta produced a function per command, a typed result and error, typed
event accessors and no `any` in any generated type; ts-rs produced type declarations only and
typed `u64` as `bigint`, which a value that crossed the IPC boundary as JSON is not.

## Decision

Use **tauri-specta**, pinned exactly (`tauri-specta = "=2.0.0-rc.30"`, `specta = "=2.0.0-rc.29"`,
`specta-typescript = "=0.0.16"`), upgraded deliberately as one set: tauri-specta pins `specta` with
`=` itself, and RCs change the API (rc.24 removed `BigIntExportBehavior`).

- **One builder.** The shell crate's `bindings()` (`apps/desktop/src-tauri/src/lib.rs`) registers
  every Tauri command (`collect_commands!`) and event (`collect_events!`); the Tauri builder takes
  its `invoke_handler()` and calls `mount_events()` in `setup`. A command or event that is not on
  this builder has no binding.
- **Generation.** The ignored test `tests::export_bindings` exports the bindings with
  `specta_typescript::Typescript` to the file named by `KEEL_BINDINGS_OUT`. The app never writes
  the bindings at runtime. The exporter is a dev-dependency of the shell crate.
- **One command regenerates and checks:** `bash scripts/check-bindings.sh` writes
  `apps/desktop/src/lib/bindings.gen.ts` and fails when it differs from the git index, when the
  generator fails or writes nothing, or when the file is not tracked. `scripts/gate.sh` runs it, so
  CI fails on stale bindings.
- **Errors:** `ErrorHandlingMode::Result`. A command returning `Result<T, CommandError>` resolves to
  `{ status: "ok"; data: T } | { status: "error"; error: CommandError }`; a command that cannot fail
  resolves to `T`. Tauri rejects framework failures (unknown command, bad argument, permission
  denied) with a plain string, which this mode also returns as `error`, typed as the command's
  error type. The frontend's command layer therefore treats an `error` that is not an object with
  a `kind` as a framework failure, not as a `CommandError`.
- **Wide integers:** the exporter's default stays on: `u64`, `i64`, `usize` and the other wide
  integers fail the export. A type crossing the boundary uses `u32`/`i32` where the value fits, or
  serializes the value as a string and declares `#[specta(type = String)]`. A field that may
  accept rounding past 2^53 − 1 says so on the field; the builder-wide
  `dangerously_cast_bigints_to_number()` and the `bigint` semantic mapping are not used.
- **Other mappings, as generated:** UUIDs and newtype IDs are `string`; `chrono::DateTime<Utc>` is
  `string` (RFC 3339); `Option<T>` is `T | null`, optional in argument types; tagged enums are
  discriminated unions on their tag. Types whose serialized and deserialized forms differ are split
  into `X_Serialize` and `X_Deserialize`, and each command uses the right one.

## Consequences

- `apps/desktop/src/lib/bindings.gen.ts` is generated, committed, excluded from review counts and
  from ESLint (its runtime helpers use `any`), typechecked by `tsc`, and checked in CI.
- Command and query payload types live in Rust only and derive `specta::Type`; the frontend
  imports them from the bindings.
- The frontend depends on `@tauri-apps/api` (2.x), which the generated file imports.
- An exact version pin on an RC dependency is a maintenance cost the ADR accepts consciously.
- Generation is proven on Windows; the first `linux` CI run proves the same bytes come out on
  Linux.

## Implementation notes

- **2026-12-11:** mappings the bindings use that the decision above does not list. They add no
  rule.
  - **`FiniteNumber`.** `keel_domain::wire::FiniteNumber` is a stand-in named in
    `#[specta(type = ...)]`; the exporter writes `number` for it, and no value of it is built.
    Three places use it: `Timestamp` (an `i64` of milliseconds), `AttachmentRef.size` (a `u64` of
    bytes) and `HistoryPage.total` (a `u64` count). They serialize as JSON numbers, which
    JavaScript reads as doubles, so a value past 2^53 − 1 would round. This is the form the code
    uses for a wide integer that crosses as a number. The comments on `Timestamp` (exact until the
    year 287396) and `AttachmentRef.size` (exact up to 8 PiB) give the range in which the number
    is exact; as of this note, the comment on `HistoryPage.total` does not. `PeerId` (a `u64`)
    and `Version` do not use it: both are `#[specta(type = String)]`.
  - **`JsonValue`.** `keel_domain::wire::JsonValue` stands in for `serde_json::Value`, which the
    core keeps in Rust. It has the same variants with numbers as `f64`, and is generated as
    `null | boolean | number | null | string | JsonValue[] | { [key in string]: JsonValue }`.
    Custom field values use it: `CreateItem.fields`, `SetFieldValue.value`, `Node.field_values`
    and `FieldChange.old` / `new`.
  - **`KeelError`.** Its `Serialize` and `specta::Type` are written by hand in
    `crates/keel-core/src/error.rs` through a private enum, tagged `kind` in snake case. Every
    kind carries `message`; `not_found` adds `entity` and `id`, and `read_only` adds `doc_version`
    and `supported`. The error types of the domain nested in a `KeelError` are not part of the
    wire form. No command returns it directly, so the generated bindings do not export it: the
    shell's `CommandError` carries these forms to the frontend.
  - **`Version` and `PeerId`.** Both are strings: a `Version` is the lower-case hex of its bytes,
    a `PeerId` its decimal digits.
  - **Commands.** The shell registers `app_info`, `workspace_info`, `core_execute`, `core_query`,
    `workspaces_list`, `workspace_create`, `workspace_open`, `workspace_current` and
    `data_dir_hazard`, and the `CoreChanged` event. `core_execute` takes `workspace` (a
    `WorkspaceId` or `null`) and then a `Command`, and `core_query` takes `workspace` and then a
    `Query`, so a core command or query does not get a Tauri command of its own. `workspace` names
    the workspace the app meant the call for: the shell runs the call on the open workspace only
    when that is the one named, and refuses a call for another with `workspace_changed` without
    running it, so a switch made after the app sent a call cannot move it onto the new workspace. A
    call with `null` runs on whatever workspace is open; the app sends `null` only until it has been
    told which workspace is open (`apps/desktop/src/lib/core.ts`) and names it in every call after.
    `core_execute` and `core_query` return the shell's `CommandError` as their error, and so does
    `workspace_info`, which returns a `WorkspaceInfo`; the four workspace commands do too, and
    return `WorkspaceSummary` values (`workspaces_list`, `workspace_create`, `workspace_current`) or
    a `WorkspaceInfo` (`workspace_open`); `data_dir_hazard` returns the synced folder the data
    directory lies in, or nothing, with the same error. `CommandError` is tagged `kind` in snake
    case, every kind carries `message`, and it has nine kinds in
    `apps/desktop/src-tauri/src/commands.rs`: `validation`, `not_found` (adds `entity` and `id`),
    `read_only` (adds `doc_version` and `supported`), `conflict` and `storage` have the forms of the
    matching `KeelError` kinds; `workspace_closed` (the open workspace was closed by a failure it
    could not recover from, and every call fails until `workspace_info` is asked to retry),
    `workspace_changed` (a call was meant for a workspace that is no longer the open one, and
    nothing ran), `startup` (the app could not open a workspace at start) and `other` (a failure
    none of the others describes) are the shell's.
  - **What `FiniteNumber` depends on.** It is an untagged enum with the attribute
    `specta:finite_number`, which `specta-typescript` 0.0.16 reads when it writes an enum and
    answers with `number`. `specta` rc.29 sets the same attribute on its own `serde_json::Number`.
    The name belongs to the pinned versions, and the pins are exact. Nothing else in the
    workspace's crates names the attribute. A release that stopped reading it would change the
    generated file, and the step "bindings are current" of the gate (`scripts/check-bindings.sh`)
    fails on that difference.

## References

- tauri-specta: <https://github.com/specta-rs/tauri-specta>, <https://crates.io/crates/tauri-specta>
- specta: <https://crates.io/crates/specta>
- ts-rs: <https://github.com/Aleph-Alpha/ts-rs>
- TauRPC: <https://github.com/MatsDK/TauRPC>
- Spike report: [`docs/spikes/type-generation.md`](../spikes/type-generation.md)
