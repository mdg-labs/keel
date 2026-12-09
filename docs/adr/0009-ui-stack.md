# ADR-0009: UI stack: Tailwind v4 and coss ui on Base UI

- Status: accepted (design-token and setup details are filled in by the M0 coss setup spike)
- Date: 2026-12-09

## Context

Keel needs a modern, accessible, keyboard-friendly UI with one consistent component set and dark
mode, that agents can extend without inventing components.

## Decision

1. **Tailwind CSS v4** (4.3.x, via `@tailwindcss/vite`).
2. **coss ui** (<https://coss.com/ui>, MIT, the design system of Cal.com) for components. It is built
   on **Base UI** (`@base-ui/react`, stable since 1.0; 1.9.0 on 2026-12-09). Components are copied
   into the repo as source through the shadcn CLI registry `@coss`
   (`https://coss.com/ui/r/{name}.json`), e.g. `npx shadcn@latest add @coss/dialog`.
3. **No Radix and no second component library.** Anything coss does not offer is built from Base
   UI primitives in the coss style.
4. **Design tokens** are CSS variables in coss/shadcn naming (`--background`, `--foreground`,
   `--primary`, …, plus `--info`, `--success`, `--warning`, `--destructive-foreground`, sidebar and
   chart sets), with a light and a dark set; dark mode is class-based (`.dark`).
5. **Agent guidance:** the official coss agent skills (`coss`, `coss-particles`, from
   `cosscom/ui`) are installed into the repo, and CLAUDE.md points to them and to
   <https://coss.com/ui/llms.txt>. Install command (verified docs):
   `npx skills add cosscom/ui` (installer: the `skills` npm package, Node ≥ 22.20). On Windows the
   files are copied, not symlinked (`--copy`), because symlinks are unreliable there.
6. Related choices made with this stack (each confirmed when first used): TanStack Router and
   TanStack Query (Query caches results of core queries and is invalidated by core change events),
   TanStack Table v9 (used by coss table particles), `lucide-react` icons (coss dependency).

## Consequences

- Components are owned source in `apps/desktop/src/components/ui/`; updating them is a deliberate
  `shadcn add --diff` step.
- coss is Next.js-oriented in places (`@coss/fonts` configures fonts in `layout.tsx`); in Vite the
  fonts are wired by hand. The spike documents it.
- The coss skill says "Sheet has been replaced by Drawer"; Keel uses Drawer for new edge panels.
- Drag and drop for the board is not part of coss; the library is chosen in M2 (candidates:
  `@dnd-kit/core` 6.3.1, stable but unreleased since 2024-12; `@dnd-kit/react` 0.5.x, pre-1.0 with
  an open React 19 Strict Mode issue; `@atlaskit/pragmatic-drag-and-drop` 4.0.0, Apache-2.0).

## Alternatives considered

- **shadcn/ui on Radix:** the most common choice, but Radix is excluded by decision and Base UI is
  the maintained successor path.
- **A full component framework (MUI, Mantine):** heavier, harder to theme to one token set, and
  outside the decided stack.

## References

- coss ui: <https://coss.com/ui>, repo <https://github.com/cosscom/ui>, get started
  <https://coss.com/ui/docs/get-started.md>, skills <https://coss.com/ui/docs/skills>
- Base UI: <https://base-ui.com/react/overview/releases>
- skills CLI: <https://github.com/vercel-labs/skills>
