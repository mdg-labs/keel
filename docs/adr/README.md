# Architecture Decision Records

One decision per file, numbered in order. An ADR is never rewritten after it is accepted: a later
decision that changes it is a new ADR that says which one it supersedes, and the old one's status
becomes `superseded by ADR-NNNN`. Two things are not a rewrite: the spike or item an ADR names
fills in what the ADR left to it (a `proposed` decision, or an "Implementation notes" section on
an accepted one), and until the M0 and M1 issues exist on GitHub the ADRs are still drafts.

Statuses:

- `proposed`: the direction is set, but a spike or open question decides it. The ADR names the
  spike issue that settles it.
- `accepted`: binding for all work.
- `superseded by ADR-NNNN`.

| ADR | Decision | Status |
|-----|----------|--------|
| [0001](0001-app-shell-tauri.md) | App shell: Tauri 2, Rust core, React + TypeScript | accepted |
| [0002](0002-local-first-crdt-source-of-truth.md) | CRDT document is the source of truth, SQLite is a rebuildable index | accepted |
| [0003](0003-crdt-library.md) | CRDT library: Loro or Automerge | accepted |
| [0004](0004-single-write-path.md) | Every change goes through the core command layer | accepted |
| [0005](0005-sync-ready-data-model.md) | Sync-ready data model from day one | accepted |
| [0006](0006-convergence-tests.md) | Property-based convergence tests from M1 | accepted |
| [0007](0007-sync-via-dumb-relay.md) | Later sync through a dumb relay server | accepted |
| [0008](0008-rust-to-typescript-types.md) | Rust → TypeScript type generation for commands | accepted |
| [0009](0009-ui-stack.md) | UI stack: Tailwind v4 and coss ui on Base UI | accepted |
| [0010](0010-gantt-library.md) | Gantt library | accepted |
| [0011](0011-kaneo-visual-reference.md) | Kaneo as visual reference, provenance for borrowed code | accepted |
| [0012](0012-agent-access-process-model.md) | Agent access: CLI and stdio MCP server, process model | accepted |
| [0013](0013-testing-and-ci.md) | Testing and CI strategy | accepted |
| [0014](0014-persistence-on-disk.md) | Persistence on disk: workspace folder, update log, snapshots | proposed |

## Template

```markdown
# ADR-NNNN: <decision in a few words>

- Status: proposed | accepted | superseded by ADR-NNNN
- Date: YYYY-MM-DD
- Settled by: <spike issue, only while proposed>

## Context

## Decision

## Consequences

## Alternatives considered

## References
```
