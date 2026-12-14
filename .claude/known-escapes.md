# Known escapes

Defect patterns that passed a `task-verifier` PASS and were later confirmed
real in review (CodeRabbit on a promotion or unit PR). `task-executor` checks
its change against this list before committing; `task-verifier` checks each
commit against it under layers 6 and 7. `pr-review` appends a line whenever it
fixes a confirmed finding whose pattern is not here yet.

One line per pattern: **category** — what goes wrong — where it was seen.
Keep it to patterns, not individual bugs; merge a new instance into an
existing line by adding its PR number.

## Docs

- **Overstated evidence** — an ADR or spike report says more than the spike code did (an edit
  "routed through a command" that was only recorded and vetoed; a guarantee stated for every
  command that holds only for commands that write an operation; a decision row that calls
  scripted pointer events a drag) — PR 42, PR 175
- **Missing prerequisite** — a guide lists a command that only works after a step the gate runs
  (dependency install) without naming that step — PR 42
- **ADR allows what the code must refuse** — a design record describes continuing past a
  damaged artefact that the implementation has to stop on — PR 118

## CI and scripts

- **Check narrower than its rule** — a script enforces fewer cases than the rule the docs state
  for it (a forbidden list that omits a crate the "only X" rule excludes) — PR 42

## UI

- **Wrapper drops caller classes** — a component sets a fixed `className` and then spreads
  `props`, so a caller's `className` replaces the defaults instead of merging through `cn` — PR 42
- **Unnamed or hidden-but-focusable UI** — a dialog without an accessible name; content moved off
  screen that stays in the tab order — PR 42
- **Dead side effect in copied code** — a copied component keeps a write nothing reads (a cookie
  no code loads) — PR 42

## Packaging

- **Notices not shipped** — a bundled third-party asset whose license requires its notice, with
  the notice file missing from the installer's resources — PR 42

## Storage and persistence

- **Creation not made durable** — a new file or directory is not followed by a sync of its
  parent directory, so a crash can lose a creation that was already acknowledged — PR 118
- **Side effects before validation** — an open or a creation writes, locks or creates files
  before it has checked the schema version or that the folder is its own — PR 118
- **Failure leaves a usable half state** — a failed migration step still commits the new
  version, a partly replayed compaction stays writable, or a compaction goes on past a damaged
  newer snapshot — PR 118
- **Unbounded work on stored input** — a search, an allocation or a counter driven by what is on
  disk has no budget, or panics at its limit instead of returning an error — PR 118
- **Lenient decoding** — a reader accepts a shape the format does not allow (a container in a
  scalar field, a set entry that is not `true`, a non-map row, a malformed ID read as absent)
  instead of reporting it — PR 118
- **State not rechecked after a lock gap** — a step that released or replaced a lock goes on
  with what it read before (a log writer, a reused peer ID an orphaned record still needs, a new
  ID for a creation that is resumed) — PR 118

## Commands and domain

- **Inverse that cannot restore** — a command returns an undo that cannot reproduce the old
  state (an assignee or option deleted since, a view that would no longer validate) — PR 118
- **Derived value skips a write-path limit** — a conversion, normalization or parser writes a
  value that ordinary validation would refuse (joined names over the text limit, an unchecked
  bracketed host) — PR 118
- **Batch-blind check** — a check reads the committed document and misses what earlier commands
  of the same batch created — PR 118
- **Changed set narrower than what reads differently** — a command, an import replay or a write
  recovery reports only what it wrote, while other entities now read differently (a tombstone
  derived from a mark, item values that a new option makes readable, changes a reopen loaded)
  — PR 118
- **Repair or marker misclassified** — a repair counted as a no-op, a marker computed from the
  stored place instead of the resolved one, or an invariant check that omits a state the repair
  handles — PR 118

## Index

- **Index trusted without checking** — an index file reported fresh before its schema is
  checked, or rows deleted by a column that is not unique in that table — PR 118
- **Lossy dump or export** — a canonical dump or export drops what it has to keep (embedded NUL
  characters, valid siblings of an unrepresentable value, roots outside the current schema)
  — PR 118

## Platform paths

- **Path edge cases** — a relative `XDG_DATA_HOME` accepted, a Windows path with a trailing
  period not matched, a scratch directory created without exclusive creation — PR 118

## Tests

- **Test passes without exercising its claim** — the test accepts the outcome without proving
  that the path ran (a child that never reached its stage, a compaction that did not compact, a
  batch that did not commit, a concurrent edit that did not conflict, two errors counted as
  agreement, one variant's tally standing in for another, a generator that never makes the
  targeted shape, a blur that sends what the unmount was to send, a mock answer built after
  the state it should predate changed, an optimistic state that already satisfies the
  assertion) — PR 118, PR 175
- **Child-process inputs through text** — several values joined into one environment variable,
  or paths converted to UTF-8, instead of one variable per value set from a `Path` — PR 118
- **Cleanup and ordering in tests** — a helper thread or lock not released when the test
  unwinds, a temporary directory removed before its handles close (Windows), a lock released
  before contention was observed, setup timed with the operation — PR 118
- **Mock looser than the core** — the test double ignores a predicate the app sends, answers
  another inverse than the core, or accepts what the core refuses, so a test passes on behaviour
  the product does not have — PR 175
- **Partial assertion** — a test compares part of a value whose whole is the contract (the error
  kind only, one of several renamed values, inserted nodes not checked exactly once, an event
  matched to the wrong write) — PR 118

## UI and desktop shell

- **Query state read as idle** — pagination allowed during a background refetch (a next-page
  retry that cancels the running refresh), local core requests paused because the browser
  reports offline, scroll restoration skipped when switching between cached entries
  — PR 118, PR 175
- **Retry that cannot recover** — a retry action does nothing once the session it would retry
  has closed, or forgets after a failed attempt which workspace it was reopening
  — PR 118, PR 175
- **Failed refetch read as nothing loaded, or as empty** — a query that keeps its data after a
  failed refetch is treated as unloaded, which unmounts a form or editor with what was typed in
  it, or its cached empty result shows the empty state with no error and no retry; a pending or
  failed list rendered as "none" — PR 175
- **Late answer applied over newer state** — the code after an awaited command or read clears
  a field, restores a value, sets an error or a notice, or closes a dialog without checking that
  the user typed, a newer request ran or another dialog opened meanwhile — PR 175
- **Editable or dismissable while its command runs** — a control whose draft is tied to the
  stored value, or a dialog that reports an irreversible result, stays usable during the
  command, so the edit is dropped or the report never shown; a cell that reopens with the old
  value before the refetch brings the new one — PR 175
- **Chosen value silently replaced** — a selection that is no longer offered becomes the
  default instead of asking again (a parent that was deleted while the dialog was open)
  — PR 175
- **Action offered where it cannot succeed** — an add or open control shown where its result
  cannot be what the label says (a group no new item can belong to, a link whose address is
  being replaced), or a preset dropped on the way to a fallback dialog — PR 175
- **Label from a capped page** — a current value shown by its raw ID because its name is looked
  up only in the first page of candidates — PR 175
- **Enter commits during composition** — an Enter handler that blurs or submits without
  checking `isComposing`, so confirming an input method candidate sends the value — PR 175
- **Client limit checked on add only** — a size or count limit enforced when an entry is added
  and not when one is edited into a larger one — PR 175
- **Published before the last fallible step** — a switch attaches, remembers and replaces the
  open session before a read whose failure is reported as "nothing changed" — PR 175
