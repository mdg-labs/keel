# Spike: Rust-to-TypeScript binding generation, tauri-specta or ts-rs

- ADR: [ADR-0008](../adr/0008-rust-to-typescript-types.md) (settled by this spike), Q3 in
  [open questions](../open-questions.md)
- Code: `spikes/type-generation/` (standalone Cargo project, not a workspace member); the chosen
  setup lives in `apps/desktop/src-tauri/src/lib.rs`, `scripts/check-bindings.sh` and
  `apps/desktop/src/components/app-version.tsx`
- Date: 2026-12-09

## Verdict

**tauri-specta 2.0.0-rc.30, pinned `=2.0.0-rc.30`, with `specta` `=2.0.0-rc.29` and
`specta-typescript` `=0.0.16`.** It generates one typed function per command, a typed result and
error for `Result<T, KeelError>`, typed event accessors, and no `any` in any generated type. ts-rs
12.0.1 is rejected: it generates type declarations only, so every command wrapper and every event
listener would be written by hand, and by default it types `u64` as `bigint`, which the value is
not after it crosses the IPC boundary as JSON.

| Required by ADR-0008 | tauri-specta 2.0.0-rc.30 | ts-rs 12.0.1 |
|---|---|---|
| Tagged command enum | `{ type: "CreateTask"; projectId: ProjectId; ... } \| ...` | `{ "type": "CreateTask", projectId: ProjectId, ... } \| ...` |
| `Result<T, KeelError>` | `Promise<{ status: "ok"; data: T } \| { status: "error"; error: KeelError }>` per command | no commands; `KeelError` as a type only |
| UUID | `string` (newtype IDs: `type TaskId = string`) | `string` (same) |
| Timestamps (`chrono::DateTime<Utc>`) | `string` | `string` |
| `Option` fields | `T \| null`; input types mark them optional (`due?: string \| null`) | `T \| null`, key always required |
| `u64` | export **fails** unless each one is given a wire type (see Wide integers) | `bigint` (wrong at runtime); `number` with `with_large_int("number")` |
| `any` / `unknown` | none in generated types; `any` in 3 places of the generated runtime helpers | none |
| Function per command | yes | no |
| Typed events, Rust to UI | yes (`events.workspaceChanged.listen(...)`) | no (payload type only) |
| Stale-bindings check in CI | `scripts/check-bindings.sh`, in `scripts/gate.sh` | not built |
| Windows and Linux CI | generated and checked on Windows here; Linux: see Proves after landing | not checked |

The fallback named in ADR-0008 ("RC churn or its handling of Keel's command enums unacceptable")
is not triggered: the enums, results and IDs come out as the table shows, and the churn is real
but contained by the exact pins (see Release-candidate risk).

## Sample types

`spikes/type-generation/src/lib.rs` defines, with both derives (`specta::Type` under the `specta`
feature, `ts_rs::TS` under `ts-rs`), types shaped like the planned core API: `ProjectId(Uuid)` and
`TaskId(Uuid)` (UUIDv7), a `Command` enum tagged by `type` with three variants
(`CreateTask`, `RenameTask`, `DeleteTask`), a `Query` enum tagged by `type` whose `ListTasks`
variant holds a `TaskFilter` struct, `Task`, `TaskPage`, `CommandOutcome`, a `KeelError` enum
tagged by `kind`, `chrono::DateTime<Utc>` timestamps, `Option` fields, `u64` counters (`revision`,
`total`, `version`, `expectedVersion`), and one event payload `WorkspaceChanged`. Fields are
camelCase on the wire (`rename_all` / `rename_all_fields`). Three Tauri commands return
`Result<CommandOutcome, KeelError>`, `Result<TaskPage, KeelError>` and
`Result<Option<Task>, KeelError>`.

Timestamps are `chrono`, not `jiff`, because the two tools support different `jiff` majors:
specta's `jiff1` feature depends on `jiff` 1.x, ts-rs's `jiff-impl` on `jiff` 0.2 (their
`Cargo.toml` files in the registry). The core has not chosen a time crate yet; both tools map
`chrono::DateTime<Utc>` to `string`, and specta's default semantic rules also know
`jiff::Timestamp` (`specta-typescript-0.0.16/src/semantic.rs`, rule `Timestamp`).

## tauri-specta 2.0.0-rc.30

`src/bin/specta_export.rs` registers the three commands and the event on a
`tauri_specta::Builder` and exports four configurations. It uses Tauri's mock runtime
(`tauri` with `default-features = false, features = ["test"]`): built against WebView2, the spike
binary has no Windows app manifest and exits with `0xc0000139` (`STATUS_ENTRYPOINT_NOT_FOUND`)
before `main`, which this spike hit first. The shell crate does not have this problem: its
`tauri-build` links the manifest into every target, test binaries included
(`tauri-build-2.8.0/src/lib.rs`, the comment above `compile_for_everything`), and its export test
runs with the real `tauri::Wry` runtime.

Output of `cargo run --features specta --bin specta_export -- out/specta`:

```text
default: export failed: Attempted to export "keel_type_generation_spike::CommandOutcome.version" but Specta forbids exporting BigInt-style types (usize, isize, i64, u64, i128, u128) to avoid precision loss. See https://docs.rs/specta-typescript/latest/specta_typescript/struct.Error.html#bigint-forbidden for a full explanation.
Rust type: keel_type_generation_spike::CommandOutcome at src\lib.rs:95:39
throw-number: wrote out/specta\throw-number.ts
result-number: wrote out/specta\result-number.ts
result-bigint: wrote out/specta\result-bigint.ts
```

Excerpt of `result-number.ts` (`ErrorHandlingMode::Result`, `dangerously_cast_bigints_to_number()`):

```ts
export const commands = {
	execute: (command: Command_Deserialize, options?: InvokeOptions) => typedError<CommandOutcome, KeelError>(__TAURI_INVOKE("execute", { command }, options)),
	listTasks: (query: Query_Deserialize, options?: InvokeOptions) => typedError<TaskPage_Serialize, KeelError>(__TAURI_INVOKE("list_tasks", { query }, options)),
	getTask: (taskId: TaskId, options?: InvokeOptions) => typedError<Task_Serialize | null, KeelError>(__TAURI_INVOKE("get_task", { taskId }, options)),
};

export const events = {
	workspaceChanged: makeEvent<WorkspaceChanged, WorkspaceChanged>("workspace-changed"),
};

export type Command_Deserialize = { type: "CreateTask"; projectId: ProjectId; parentId?: TaskId | null; title: string; due?: string | null } | { type: "RenameTask"; taskId: TaskId; title: string } | { type: "DeleteTask"; taskId: TaskId };

export type KeelError = { kind: "NotFound"; id: string } | { kind: "Validation"; field: string; message: string } | { kind: "Conflict"; expectedVersion: number; actualVersion: number } | { kind: "Storage"; message: string };

export type TaskId = string;

export type Task_Serialize = {
	id: TaskId,
	projectId: ProjectId,
	parentId: TaskId | null,
	title: string,
	createdAt: string,
	due: string | null,
	/**  Edits applied to this task (a `u64` counter). */
	revision: number,
};

export type WorkspaceChanged = {
	version: number,
	entityIds: string[],
	author: string,
	at: string,
};
```

- **Functions per command:** yes, one per `#[tauri::command]` listed in `collect_commands!`, with
  the argument names Tauri expects (`taskId`) and the Rust doc comment as JSDoc.
- **Serde phases:** a type whose serialized and deserialized forms differ is split into
  `X_Serialize` (what Rust sends) and `X_Deserialize` (what Rust accepts), and each command uses
  the right one: arguments are `_Deserialize` (an `Option` field may be left out), results
  `_Serialize` (an `Option` field is always present, possibly `null`). `X` itself is the union.
  `Builder::disable_serde_phases()` turns this off.
- **Errors:** in `Result` mode a command returning `Result<T, E>` resolves to
  `{ status: "ok"; data: T } | { status: "error"; error: E }`; in the default `Throw` mode
  (`throw-number.ts`) it is `Promise<T>` and `E` does not appear. A command that cannot fail stays
  `Promise<T>` in either mode (the product's `appInfo`).
- **UUID, timestamps:** `string`. With `semantic_types(...)` (`result-bigint.ts`) timestamps become
  `Date` and the bindings wrap each result in a generated conversion (`new Date(...)`,
  `BigInt(...)`).
- **`any` / `unknown`:** no generated type contains either. The runtime helpers emitted into the
  same file use `any` three times (`e as any` in `typedError`, `deserialize?: (payload: any)` and
  `Event<any>` in `makeEvent`) and `unknown` in casts; this is why ESLint skips the generated file.
- **Determinism:** three runs of the four configurations gave identical bytes (one SHA-256 for
  all); no generated file contains `\r`, an absolute path or a date.
- **Build cost (spike, mock runtime, debug):** cold build of the exporter 36.8 s and 38.1 s (209
  crates, Tauri included); rebuild after touching `src/lib.rs` 2.4 to 2.5 s (3 runs). With the
  WebView2 runtime the cold build compiled 221 crates in 49.6 s.

### Wide integers

specta-typescript refuses `usize`, `isize`, `i64`, `u64`, `i128` and `u128` by default (the error
above). Its documentation (`specta-typescript-0.0.16/src/error.rs`, "BigInt Forbidden") gives the
reason, that `JSON.parse` rounds integers past 2^53 − 1 without an error, and the ways out:

| Way out | TypeScript | What is lost |
|---|---|---|
| `Builder::dangerously_cast_bigints_to_number()` | `number` for every wide integer in every command and event | values above 2^53 − 1 are silently rounded; applies to fields added later too |
| `semantic_types(Configuration::default().enable_lossless_bigints())` | `bigint`, converted with `BigInt(value)` in the generated wrapper | exact only if the value arrives as a string; a JSON number above 2^53 − 1 is already rounded before `BigInt()` sees it (stated in the same docs). It also turns timestamps into `Date` and is not supported with `Builder::mocks()` |
| `u32` / `i32` where the value fits | `number` | nothing |
| serialize as a string and declare `#[specta(type = String)]` | `string` | nothing; the UI parses it when it needs arithmetic |
| `#[specta(type = specta_typescript::Number)]` on one field (documented, not tried here) | `number` | the same rounding, accepted for that field only |

ADR-0008 keeps the default refusal, so every wide integer at the boundary is a deliberate choice
made in the type itself.

### Release-candidate risk

crates.io lists tauri-specta rc.24 (2026-03-30), rc.25 (2026-05-08), rc.26 (2026-10-21), rc.28
(2026-11-11), rc.29 (2026-11-13) and rc.30 (2026-12-09), and specta rc.23 to rc.29 between
2026-03-02 and 2026-12-08 (crates.io versions API, read 2026-12-09). The API does change between
RCs: specta-typescript's own docs record that rc.24 removed `BigIntExportBehavior`. tauri-specta
pins `specta` itself with `=2.0.0-rc.29` and `tauri-specta-macros` with `=2.0.0-rc.30`
(`tauri-specta-2.0.0-rc.30/Cargo.toml`), so the three crates move together; the specta crates
declare `rust-version = 1.95`. tauri-specta needs `tauri >= 2.13, < 3.0.0-beta`, enables Tauri's
`specta` feature, which implements specta's traits for Tauri's injected arguments such as
`AppHandle` and `State` (`tauri-2.13.0/src/lib.rs`, `#[cfg(feature = "specta")]` block), and by
default pulls `tauri-specta-pin` 0.1.1, which only constrains `tauri` to 2.x.

## ts-rs 12.0.1

`src/bin/ts_rs_export.rs` calls `TS::export_all` for each top-level type, once with the default
configuration and once with `Config::with_large_int("number")`, into `out/ts-rs/default/` and
`out/ts-rs/number/`, one file per type with relative `import type` lines.

```ts
// This file was generated by [ts-rs](https://github.com/Aleph-Alpha/ts-rs). Do not edit this file manually.
import type { ProjectId } from "./ProjectId";
import type { TaskId } from "./TaskId";

/**
 * A write command, tagged by `type` on the wire.
 */
export type Command = { "type": "CreateTask", projectId: ProjectId, parentId: TaskId | null, title: string, due: string | null, } | { "type": "RenameTask", taskId: TaskId, title: string, } | { "type": "DeleteTask", taskId: TaskId, };

export type KeelError = { "kind": "NotFound", id: string, } | { "kind": "Validation", field: string, message: string, } | { "kind": "Conflict", expectedVersion: bigint, actualVersion: bigint, } | { "kind": "Storage", message: string, };

export type TaskPage = { tasks: Array<Task>, total: bigint, };
```

- **Functions per command:** no. ts-rs knows types, not Tauri commands; each command's function,
  argument names and result type would be hand-written next to the generated types.
- **`Result<T, KeelError>`:** only `KeelError` as a type; how a rejection maps to it is up to the
  hand-written wrapper.
- **UUID, timestamps:** `string`. **`Option`:** `T | null` with the key required, for input and
  output alike.
- **`u64`:** `bigint` by default (`TS_RS_LARGE_INT`, `ts-rs-12.0.1/src/lib.rs`). A `u64` sent
  through Tauri's JSON IPC arrives as a JavaScript `number`, so the declared type is wrong at
  runtime; `with_large_int("number")` makes it `number` for every wide integer, with the same
  rounding as above and no per-field choice.
- **Events:** the payload type only; listening, the event name and the payload type are connected
  by hand.
- **`any` / `unknown`:** none.
- **Build cost (debug):** cold build 7.3 s and 7.4 s (no Tauri needed); rebuild after touching
  `src/lib.rs` 1.2 s (2 of 3 runs; the first took 7.9 s).

## The setup left in the product

- `apps/desktop/src-tauri/src/lib.rs`: the `app_info` command (returns `AppInfo { name, version }`
  from the app's package info, which `tauri.conf.json` sets; it reads nothing from disk), the
  `WorkspaceChanged` event (a unit struct, payload `null`; nothing emits it before the core has
  commands), and `bindings()`, the tauri-specta builder with `ErrorHandlingMode::Result` whose
  `invoke_handler()` and `mount_events()` the Tauri builder uses. The ignored test
  `tests::export_bindings` writes the bindings to the file named by `KEEL_BINDINGS_OUT`.
- `apps/desktop/src-tauri/Cargo.toml`: `specta`, `tauri-specta` (feature `derive`) and `serde` as
  dependencies; the TypeScript exporter (`tauri-specta` feature `typescript`, `specta-typescript`)
  is a dev-dependency only, so it is not part of the app build.
- `apps/desktop/src/lib/bindings.gen.ts`: the generated file, committed. It imports
  `@tauri-apps/api` 2.13.0, now a production dependency of the frontend.
- `apps/desktop/src/components/app-version.tsx`: the sidebar footer shows "Keel 0.0.0" from
  `commands.appInfo()`, a skeleton while it loads, and "Version unavailable" (the rejection as its
  tooltip) when the call fails. `app-version.test.tsx` covers both paths with `mockIPC`, and
  `App.test.tsx` renders the whole screen with `mockIPC` answering `app_info`.
- `apps/desktop/eslint.config.js` ignores `src/lib/bindings.gen.ts`; `tsc` still typechecks it
  (`tsconfig.json` includes `src`).
- `scripts/check-bindings.sh`, called by `scripts/gate.sh` after `cargo test`.

### Regenerating and checking

One command does both, in Git Bash on Windows and in bash on Linux:

```bash
bash scripts/check-bindings.sh
```

It runs `cargo test -p keel-desktop --lib -- --ignored --exact tests::export_bindings` with
`KEEL_BINDINGS_OUT` pointing into a temporary directory, fails if that run fails or leaves the file
missing or empty, copies the result over `apps/desktop/src/lib/bindings.gen.ts`, and fails when
`git diff --exit-code` shows a change against the git index. It also fails when the file is not
tracked, because `git diff` reports nothing for an untracked file. After an intended change:
run it, review and stage the rewritten file, run it again.

Run times here: about 1 s when nothing changed, 5 s after touching `lib.rs`. A cold
`cargo build -p keel-desktop` took 50 s before and 50 s after adding tauri-specta (one run each,
separate empty target directories).

### Failure scenarios, reproduced

In a throwaway clone of this change (all files staged), with `CARGO_TARGET_DIR` and `TMPDIR` in a
temporary directory:

The committed file is current: `bash scripts/check-bindings.sh` printed
`check-bindings: ok (apps/desktop/src/lib/bindings.gen.ts is current)`, exit 0.

A field of the `app_info` return type renamed (`version` to `release`) without regenerating:

```text
$ bash scripts/check-bindings.sh
running 1 test
test tests::export_bindings ... ok
...
diff --git a/apps/desktop/src/lib/bindings.gen.ts b/apps/desktop/src/lib/bindings.gen.ts
@@ -56,7 +56,7 @@ export const tauriEvents = {
 /**  The app's name and version. */
 export type AppInfo = {
 	name: string,
-	version: string,
+	release: string,
 };
check-bindings: FAILED: apps/desktop/src/lib/bindings.gen.ts was stale and has been regenerated; review and commit it
exit=1
```

With the regenerated file, `tsc --noEmit -p tsconfig.json` then fails with
`src/components/app-version.tsx(41,41): error TS2339: Property 'version' does not exist on type 'AppInfo'.`

The generator fails (a `build: u64` field added to `AppInfo`); the committed file kept its SHA-256
(`6d780fde…`) and its staged state:

```text
thread 'tests::export_bindings' (1848) panicked at apps\desktop\src-tauri\src\lib.rs:86:14:
exporting the TypeScript bindings failed: Attempted to export "keel_desktop_lib::AppInfo.build" but Specta forbids exporting BigInt-style types (usize, isize, i64, u64, i128, u128) to avoid precision loss. ...
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
check-bindings: FAILED: the binding generator failed
exit=1
```

| Case | Result |
|---|---|
| Export test renamed, so the filter matches nothing (`running 0 tests`, cargo exits 0) | `FAILED: the binding generator wrote nothing`, exit 1 |
| Compile error in the shell crate | `FAILED: the binding generator failed`, exit 1 |
| `bindings.gen.ts` removed from the index (untracked) | `FAILED: ... is not tracked by git; ...`, exit 1 |
| `bindings.gen.ts` deleted from the working tree only | regenerated, equal to the index: ok, exit 0 |
| `bindings.gen.ts` added with `git add -N` (empty in the index; seen in the working copy before the file was first staged) | the whole file shown as a change, exit 1 |

### Same bytes on Windows and Linux

The check compares the generated file with the committed one, so the generator must write the same
bytes on both systems. From the generator's source and its output here:

- **Line endings:** the exporter renders the file into one `String` and writes it with
  `std::fs::write` (`tauri-specta-2.0.0-rc.30/src/lang/js_ts.rs`, `write_bindings`); the Windows
  output contains no `\r`. Doc comments come from Rust sources, which `.gitattributes` checks out
  with LF. The script overwrites the working copy with the generator's output before comparing,
  so the line endings an editor left in that file play no part.
- **Order:** types are sorted by name, then module path, then source location
  (`specta-typescript-0.0.16/src/exporter.rs`, the `sort_by` in `export`); a single-file export
  rejects two types with the same name (`exporter.rs`, the duplicate-name check), so the source
  location, the only platform-dependent key (`src\lib.rs` against `src/lib.rs`), never decides the
  order. Commands keep the order of `collect_commands!`; events sit in a `BTreeMap`. The list of
  built-in Tauri events is a static table in `js_ts.rs`. Neither tauri-specta's nor
  specta-typescript's `src/` has a `cfg` on the target platform (searched).
- **No paths, times or randomness:** the output holds no absolute path or date (searched), and five
  runs of the export test produced the same SHA-256 as the committed file.

## Reachable in the app

`pnpm --dir apps/desktop tauri dev`, with `WEBVIEW2_USER_DATA_FOLDER` pointing at a throwaway
profile and `--remote-debugging-port` set through `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS`, then a
DevTools probe that reloads the page with network tracking on:

```text
footer text: "Keel 0.0.0"
brand: "Keel"
ipc requests: ["POST http://ipc.localhost/app_info","POST http://ipc.localhost/app_info"]
```

The request goes out twice because React's `StrictMode` runs effects twice in development. The
E2E smoke test (`pnpm --dir apps/desktop run e2e`, built with `--features e2e`) still passes.

## Commands

```text
cd spikes/type-generation
cargo run --features specta --bin specta_export -- out/specta
cargo run --features ts-rs --bin ts_rs_export -- out/ts-rs
```

`out/` is ignored by git. In the product: `bash scripts/check-bindings.sh`, or the full
`bash scripts/gate.sh`.

## Dependencies

| Package | Version | License | Role |
|---|---|---|---|
| `tauri-specta` | `=2.0.0-rc.30` | MIT | builder, command collection, event derive, TS export (`typescript` feature in dev-dependencies only) |
| `specta` | `=2.0.0-rc.29` | MIT | `#[derive(Type)]` on command and event types |
| `specta-typescript` | `=0.0.16` | MIT | TypeScript exporter, dev-dependency |
| `serde` | 1.0.230 (already in the lockfile) | MIT OR Apache-2.0 | `Serialize` for the command result |
| transitive: `specta-macros` 2.0.0-rc.29, `specta-serde` 0.0.16, `tauri-specta-macros` 2.0.0-rc.30, `tauri-specta-pin` 0.1.1 | | MIT | |
| `@tauri-apps/api` (npm, production) | 2.13.0 | `Apache-2.0 OR MIT` | `invoke` and `listen`, imported by the generated bindings |

`cargo deny check licenses` passes. `scripts/check-npm-licenses.sh` now lists the expression
`Apache-2.0 OR MIT`, both of whose licenses were already allowed. ts-rs and `chrono` are spike-only.

## Design documents: confirmed, changed

- ADR-0008: accepted with the pins above, `ErrorHandlingMode::Result`, the wide-integer rule and
  the check.
- Q3: answered.
- `CLAUDE.md` "Commands": the "Regenerate TS bindings" row names `bash scripts/check-bindings.sh`.

## Proves after landing

- The `linux` CI job runs `scripts/gate.sh`, so the first push runs the bindings check on Ubuntu.
  That run is the only proof that the generator writes on Linux the bytes it writes on Windows;
  the reasons to expect it are in "Same bytes on Windows and Linux", but no Linux output was
  produced in this spike.

## Open points

- `ErrorHandlingMode::Result` types a rejection as the command's error type, but Tauri rejects
  framework failures (unknown command, bad argument, permission denied) with a plain string
  (`tauri-specta-2.0.0-rc.30/src/builder.rs`, `ErrorHandlingMode` and `error_handling` docs).
  The frontend's command layer (M1) has to tell the two apart, for example by checking that the
  error is an object with a `kind`, or use `ErrorHandlingMode::ResultUnknown`. ADR-0008 records
  this.
- Where the core's API types get `#[derive(specta::Type)]` (directly in `keel-core`, or behind a
  cargo feature only the shell enables, so the CLI and MCP server do not build specta) is for the
  core command catalog item to decide.
