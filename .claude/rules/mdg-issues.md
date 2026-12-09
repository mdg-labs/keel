---
description: Item scope — one tracked item is work that can be done and closed at the same time; how to give criteria their preconditions, when to split, and hollow blockers
---

# Item scope: one item closes as one

An item stays open until its slowest part is done, and everything it blocks
waits with it. An item that holds staging work next to a production step at
launch, or an agent's commit next to a maintainer step, keeps its dependents
blocked for no reason, and mixed items are how dependency loops form. So
**work that cannot be done and closed at the same time never goes into one
item.** `triage` applies this whenever it writes or splits an item, and
`issue-refiner` at `orchestrate`'s readiness gate, before the item counts as
ready.

## Give every acceptance criterion its precondition

For each criterion, name what it needs before it can be ticked:

| Precondition | Values |
|--------------|--------|
| **Blockers** | The items it needs first, or none |
| **Environment** | local/dev, staging, production at launch |
| **Actor** | an agent's commit, or the maintainer (a console step, a secret, a purchase, a decision) |
| **Time** | now, at launch, after another item (name it) |

Criteria whose preconditions differ so that one group could close while
another still waits are **separate items**, each with its own blocked-by
links. Criteria that share one precondition stay together.

- **A closing step that only records evidence of the same work** (tick the
  box, record the result, set `implemented`) is not a separate group.
- **One environment named for context is not a second group.** "The setting
  is read from the same variable in staging and production" is one change
  made once; "staging keys are set" and "production keys are set at launch"
  are two items.
- When the criteria name more than one environment and still close together,
  say so in a `## Preconditions` section (one line: the shared precondition
  and why). `issue-readiness.sh` sends an item whose criteria name more than
  one environment to the refiner unless that section is there.

## Splitting

- **A split keeps real work in the original item.** No item stays open only
  to track its parts: the original keeps one group of criteria, the others
  move to new items.
- **Every moved criterion names its new item** in the original body
  (`moved to #<n>`, or `<NEW-B>` until it exists), and the new item's
  `## Original report` quotes the criteria it took over and where from.
- **Edges move with the work.** A dependent that needed only the part that
  moved is re-linked to the new item; one that needed only the part that
  stayed keeps its link.

## Hollow blockers

An item that blocks others and is about to stay open only for a part its
dependents do not need is a hollow blocker. Split that part off **before**
the needed part is done, not after: the remainder becomes its own item, and
the dependents' blocked-by links stay on the part they need. On GitHub
unlink and link with `gh-helpers.sh remove-blocked-by` / `add-blocked-by`,
which keep the status labels right.
