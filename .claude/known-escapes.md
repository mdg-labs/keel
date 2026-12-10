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
  command that holds only for commands that write an operation) — PR 42
- **Missing prerequisite** — a guide lists a command that only works after a step the gate runs
  (dependency install) without naming that step — PR 42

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
