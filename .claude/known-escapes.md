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
  scripted pointer events a drag; "a failed write leaves no file" where a flush can fail after
  the file is in place; "in every backup" for content a backup of the document only leaves out)
  — PR 42, PR 175, PR 243, PR 285, PR 361
- **Missing prerequisite** — a guide lists a command that only works after a step the gate runs
  (dependency install) without naming that step — PR 42
- **ADR allows what the code must refuse** — a design record describes continuing past a
  damaged artefact that the implementation has to stop on — PR 118
- **Docs left behind by the change** — a command, hint or classification changes and the guide
  or ARCHITECTURE still shows the old form (key-based restore commands, the old list of
  destructive tools; a new error kind that the instructions an agent reads do not name; a
  format guide silent on what its import refuses or does not bring back) — PR 243, PR 285

## CI and scripts

- **Check narrower than its rule** — a script enforces fewer cases than the rule the docs state
  for it (a forbidden list that omits a crate the "only X" rule excludes) — PR 42, PR 243

## UI

- **Wrapper drops caller classes** — a component sets a fixed `className` and then spreads
  `props`, so a caller's `className` replaces the defaults instead of merging through `cn` — PR 42
- **Unnamed or hidden-but-focusable UI** — a dialog without an accessible name; content moved off
  screen that stays in the tab order — PR 42, PR 243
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
  disk has no budget, or panics at its limit instead of returning an error — PR 118, PR 243
- **Lenient decoding** — a reader accepts a shape the format does not allow (a container in a
  scalar field, a set entry that is not `true`, a non-map row, a malformed ID read as absent)
  instead of reporting it — PR 118
- **State not rechecked after a lock gap** — a step that released or replaced a lock goes on
  with what it read before (a log writer, a reused peer ID an orphaned record still needs, a new
  ID for a creation that is resumed, a slot retired while its lock was waited for)
  — PR 118, PR 204
- **New value accepted where it means nothing** — a variant added to a shared type for one query
  can also be stored by commands that take the type, where it has no effect and a build without it
  cannot read the row — PR 204
- **Report of an open dropped** — what an open or a reopen found (damage in another process's
  log that no later scan meets again) is bound to `_` and never reaches a caller — PR 243
- **Transient error kept as standing damage** — a read error the next scan retries is reported
  and kept like a log that stopped for good, or worded as damage — PR 243

## Commands and domain

- **Inverse that cannot restore** — a command returns an undo that cannot reproduce the old
  state (an assignee or option deleted since, a view that would no longer validate) — PR 118
- **Derived value skips a write-path limit** — a conversion, normalization or parser writes a
  value that ordinary validation would refuse (joined names over the text limit, an unchecked
  bracketed host) — PR 118
- **Writer accepts what its reader refuses** — a write path converts or stores a value without
  the limit the read path applies to it (nesting depth), so the write succeeds and the row is
  then left out of every read — PR 361
- **Batch-blind check** — a check reads the committed document and misses what earlier commands
  of the same batch created — PR 118
- **Changed set narrower than what reads differently** — a command, an import replay or a write
  recovery reports only what it wrote, while other entities now read differently (a tombstone
  derived from a mark, item values that a new option makes readable, changes a reopen loaded)
  — PR 118, PR 243
- **Repair or marker misclassified** — a repair counted as a no-op, a marker computed from the
  stored place instead of the resolved one, or an invariant check that omits a state the repair
  handles — PR 118
- **Absent values compared equal** — two `None` lookups (no project above either end) count as
  the same owner, so unrelated items are judged together — PR 243
- **Resolution narrower than the command** — an adapter refuses an input the command would
  accept (a deleted person or option written back unchanged by ID; a key-shaped project name
  because only items were tried) — PR 243
- **Second reading of an input disagrees with its parser** — a counter or check that walks the
  same bytes knows fewer cases than the parser it reports for (lines counted at LF only where
  the reader also ends a row at CR) — PR 285

## Index

- **Index trusted without checking** — an index file reported fresh before its schema is
  checked, or rows deleted by a column that is not unique in that table — PR 118
- **Lossy dump or export** — a canonical dump or export drops what it has to keep (embedded NUL
  characters, valid siblings of an unrepresentable value, roots outside the current schema, what
  a command newly lets an entity hold, such as a project's attachments) — PR 118, PR 361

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
  assertion, a swallowed rejection that lets a no-op pass, a setup batch whose refusal is
  dropped so the base lacks what the cases aim at) — PR 118, PR 175, PR 204, PR 243, PR 361
- **Fix without its test** — a corrected link, parameter or default that no test would miss if it
  were taken out again; a new bound on stored input (a depth limit) that no test drives past
  — PR 204, PR 361
- **Child-process inputs through text** — several values joined into one environment variable,
  or paths converted to UTF-8, instead of one variable per value set from a `Path` — PR 118
- **Cleanup and ordering in tests** — a helper thread or lock not released when the test
  unwinds, a temporary directory removed before its handles close (Windows), a lock released
  before contention was observed, setup timed with the operation, a child process spawned while
  parallel tests expect a lock they just let go of to be free — PR 118, PR 243, PR 361
- **Mock looser than the core** — the test double ignores a predicate the app sends, answers
  another inverse than the core, accepts what the core refuses, or runs a held call on state that
  changed after the call was judged, or answers one command without what its twin carries, so a
  test passes on behaviour the product does not have — PR 175, PR 204, PR 361
- **Partial assertion** — a test compares part of a value whose whole is the contract (the error
  kind only, one of several renamed values, inserted nodes not checked exactly once, an event
  matched to the wrong write) — PR 118, PR 243
- **Minimum a correct run can miss** — a property suite requires a count of a rare outcome that
  sampling can fall short of; add a fixed case or a bound no correct run misses — PR 243
- **Readiness accepted before failure checked** — a start helper takes "ready" before reading the
  failure it recorded for the same attempt — PR 243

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
  failed list rendered as "none" — PR 175, PR 243
- **Late answer applied over newer state** — the code after an awaited command or read clears
  a field, restores a value, sets an error or a notice, closes a dialog or sends the next command
  without checking that the user typed, a newer request ran, another dialog opened, or the
  workspace was switched or became read-only meanwhile, or moves the focus the user has since
  put elsewhere — PR 175, PR 204, PR 361
- **Editable or dismissable while its command runs** — a control whose draft is tied to the
  stored value, or a dialog that reports an irreversible result, stays usable during the
  command, so the edit is dropped or the report never shown; a cell that reopens with the old
  value before the refetch brings the new one — PR 175
- **Chosen value silently replaced** — a selection that is no longer offered becomes the
  default instead of asking again (a parent that was deleted while the dialog was open)
  — PR 175
- **Action offered where it cannot succeed** — an add or open control shown where its result
  cannot be what the label says (a group no new item can belong to, a link whose address is
  being replaced, a write control in a read-only workspace), or a preset dropped on the way to a
  fallback dialog — PR 175, PR 204
- **Label from a capped page** — a current value shown by its raw ID because its name is looked
  up only in the first page of candidates — PR 175
- **Enter commits during composition** — an Enter handler that blurs or submits without
  checking `isComposing`, so confirming an input method candidate sends the value — PR 175
- **Client limit checked on add only** — a size or count limit enforced when an entry is added
  and not when one is edited into a larger one — PR 175
- **Published before the last fallible step** — a switch attaches, remembers and replaces the
  open session before a read whose failure is reported as "nothing changed" — PR 175
- **Failed refetch shown as current** — an answer kept after a failed refetch is still drawn next
  to the hint that it could not be read (a marker and its repair offer for an item already fixed)
  — PR 204
- **Place taken from a stale position** — a neighbour found by an offset from an earlier count, or
  a pending move shown at "the end" of rows that can still load, names another row once the rows
  change — PR 204
- **State carried to where it is not shown** — a page saves, keeps or passes on state that only
  another page shows or can use (a list's sort saved in a board view, a saved view's ID kept on a
  page of another kind, one workspace's recent items in a palette that stays open) — PR 204
- **Input changed before an exact comparison** — text is trimmed on its way to a filter that the
  core compares as stored — PR 204
- **Local time set before the date moves** — midnight is set on a day and the date moved after it,
  so a day whose clock skips midnight gives the target day a later start — PR 204, PR 243
- **Scroll margin on another element** — a row has the margin that clears a sticky header, and the
  code scrolls or focuses a child that has none — PR 204
- **Position from where the drag began** — a drop target computed from the activation point plus
  the drag delta drifts once the page scrolls; hit-test the pointer's own coordinates — PR 243
- **Out of view read as gone** — a queued action stops because its item left the rows drawn,
  instead of reading the item, and a failed read is taken as deleted — PR 243
- **Two-digit years** — `Date.UTC` or `new Date(y, …)` maps years 0–99 to 1900–1999 in
  `LocalDate` arithmetic — PR 243
- **Query narrower than what is drawn** — a range query misses rows the view would draw (a due
  date before the start), or one view's reserve is applied to every view's loaded filters — PR 243
- **Derived flag kept on a preview** — a preview replaces dates but keeps a flag computed from the
  old ones (overdue) — PR 243
- **Stored value formatted without a range check** — a time read from the document goes to
  `toISOString` or `Intl.DateTimeFormat` during render, which throw for a value no `Date` holds
  and take the whole route down — PR 361
- **Scroll area inside a swipe surface** — a scrollable part of a toast or drawer is not marked
  for the primitive's swipe handler to ignore, so a drag that should scroll dismisses — PR 361
- **Rendered offset mapped by text search** — an offset in drawn text is placed in the source by
  finding the text there, which lands inside a character reference the renderer decoded — PR 361
- **Library cascade on delete** — rows still in the new outline are deleted with a gone parent
  (DHTMLX `deleteTask`) and re-created without their state — PR 243
- **Release tied to a render that may not come** — a turn is released on the next commit of a
  component the edit may not re-render, so queued keys stall — PR 243
- **Key handled on one child only** — Escape or another key is handled on one control of a group,
  so focus on a sibling lets it reach the enclosing panel — PR 243
- **Projected value sent as stored** — a command is built from what the view shows (the nearest
  live ancestor) where the core checks the stored value (the anchor's real parent) — PR 243
- **Overflow out of reach** — a popover list grows past the space it has with no scroll — PR 243
- **Confirmation narrower than what failed** — a flag a failed read set is cleared by a later
  success that did not repeat that read, or a kept preview waits for a read it is not drawn
  from — PR 285
- **Guard on one entry path only** — a stale-state guard that one way into a command follows
  (keys) is missing on the others (pointer edits, link edits) — PR 285
- **Target read before a wait and not sent with the call** — an action reads which workspace it
  is for, waits (a dialog), and its command then runs on whatever is open — PR 285
- **Bookkeeping on one of two paths** — a second way of replacing a session skips what the
  first records for those who wait for its users — PR 285
- **Session state kept over a replacement with the same ID** — undo entries survive when the
  open workspace is replaced by another document under its ID — PR 285

## Agent adapters

- **Printed follow-up that does not replay** — a restore or recovery command printed for an agent
  names display keys or relies on the default workspace, or is offered when the core gave no
  inverse, so running it acts elsewhere or is refused — PR 243
- **Unknown option read as input** — a positional that accepts hyphen values takes an unknown
  flag as its data and reports a data error instead of wrong usage — PR 243
- **Timestamp parsed narrower or rounded the wrong way** — an RFC 3339 form refused (lowercase
  `t`/`z`), or a finer fraction truncated so a `since` cutoff moves earlier — PR 243
- **Escape or hint list incomplete** — a sanitizer misses one bidi control, or a tool that
  overwrites or clears values is not marked destructive — PR 243
