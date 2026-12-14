# ADR-0011: Kaneo as visual inspiration, provenance for borrowed code

- Status: accepted
- Date: 2026-12-09

## Context

Kaneo (<https://github.com/usekaneo/kaneo>, MIT, © 2024 Andrej Acevski) is an open-source project
management tool with a clean layout, navigation and board/list/task views. Its web app already uses
coss ui / Base UI components (46 of 61 files in `apps/web/src/components/ui/`), Tailwind v4,
React 19 and TanStack Router/Query, which is close to Keel's stack.

## Decision

1. Kaneo is an **inspiration for principles, not a template**: how it lays out navigation, boards,
   lists and the task detail panel may inform Keel's UI, and Keel's layouts, marks and colours are
   its own. The maintainer decided on 2026-12-14: "The goal is not to copy kaneo one-to-one, it
   should be only an inspiration." The measure for every UI change is Keel's own design guide,
   [`docs/design.md`](../design.md), not Kaneo.
2. **Kaneo's data layer is not adopted:** no Hono API, Postgres/Drizzle, better-auth, websockets or
   server fetchers. Keel's views read through core queries and write through core commands.
3. Code copied or adapted from Kaneo (or any other source) gets:
   - a **provenance header** at the top of the file: source repository, commit SHA, original path,
     license, and what was changed;
   - an entry in `THIRD_PARTY_NOTICES.md` with the license text (MIT requires keeping the copyright
     notice).
4. Remaining Radix imports in Kaneo files (`@radix-ui/react-slot` in `form.tsx`, `Slot` in
   `timeline.tsx`) are ported to Base UI (`render` / `useRender`) before they enter Keel.
5. Kaneo's board uses `@dnd-kit/core`; adopting its board code does not by itself decide Keel's
   drag-and-drop library (decided in M2, see [ADR-0009](0009-ui-stack.md)).

## Consequences

- UI items can cite Kaneo files as inspiration (`apps/web/src/components/kanban-board/`,
  `list-view/`, `task/`, `app-sidebar.tsx`) and are checked against `docs/design.md`.
- Reviewers check provenance headers on every adapted file.

## References

- Kaneo: <https://github.com/usekaneo/kaneo>, license
  <https://github.com/usekaneo/kaneo/blob/main/LICENSE>
