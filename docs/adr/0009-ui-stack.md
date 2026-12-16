# ADR-0009: UI stack: Tailwind v4 and coss ui on Base UI

- Status: accepted (setup, design tokens and the description editor recorded under "Implementation notes")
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

## Implementation notes

Set up by the M0 coss setup spike ([report](../spikes/coss-setup.md)); the decision holds.

- **Tailwind** 4.3.5 through `@tailwindcss/vite`; `@/*` resolves to `apps/desktop/src/*` (Vite
  alias and tsconfig `paths`). `apps/desktop/components.json` maps `@coss` to
  `https://coss.com/ui/r/{name}.json`.
- **Components:** `pnpm --dir apps/desktop dlx shadcn@latest add @coss/ui` (shadcn 4.24.1) copied
  the primitives into `src/components/ui/` (55 files) with `src/lib/utils.ts` and
  `src/hooks/use-media-query.ts`. Runtime dependencies: `@base-ui/react` 1.9.0,
  `@daypicker/react` 10.0.2, `lucide-react`, `clsx`, `tailwind-merge`, and
  `class-variance-authority`, which ten components import but no `@coss/<name>` item declares.
  The chat `composer` (part of `@coss/ui`, not a documented primitive) is not kept: it fails the
  app's type and lint checks and Keel has no chat UI. No `@radix-ui/*` package is installed.
- **Provenance:** as [ADR-0011](0011-kaneo-visual-reference.md) §3 asks, every copied file starts
  with a header naming `cosscom/ui`, the upstream commit and path, MIT, and the local changes, and
  `THIRD_PARTY_NOTICES.md` holds the coss ui MIT notice and the OFL-1.1 notices of the bundled
  fonts. The header appears as removed lines in `shadcn add --diff` and is re-applied after an
  update (see the report).
- **Not `@coss/style`:** in a Vite app it adds the unrelated npm package `cn`, imports `geist`
  (a Next.js font package) as CSS, and sets `html { font-sans font-mono }`. Keel takes its token
  values by hand instead.
- **Tokens:** Keel's light and dark sets in `src/styles/globals.css` are the coss neutral values
  for every coss token, including `--info`, `--success`, `--warning`,
  `--destructive-foreground`, the chart, code and sidebar sets, and `--radius`. Dark mode is
  `@custom-variant dark (&:is(.dark *))` plus a `.dark { … }` block; each set also declares
  `color-scheme`.
- **Fonts:** Inter and Geist Mono come from `@fontsource-variable/inter` and
  `@fontsource-variable/geist-mono` (OFL-1.1), imported in `globals.css` and bundled by Vite, so
  nothing is fetched at runtime. `--font-sans` is Inter, `--font-heading` aliases it,
  `--font-mono` is Geist Mono.
- **Theme switch:** `ThemeProvider` keeps light / dark / system, stores the choice in
  `localStorage` (`keel.theme`), follows `prefers-color-scheme` in system mode, and toggles `.dark`
  on `<html>` without a reload. An unreadable or unknown stored value means system; a failed write
  keeps the theme for the session and shows a warning toast.
- **Agent skills:** `coss` and `coss-particles` are installed as copies under `.claude/skills/`
  with `npx skills add cosscom/ui --skill coss --skill coss-particles --agent claude-code --copy -y`
  (run through `pnpm dlx skills@1.10.1`); `skills-lock.json` pins source `cosscom/ui` and the
  commit.
- **Verified in WebView2** (Edge 158) with the sample screen: sidebar, button, dialog, menu, toast
  and command palette in both themes, screenshots in `docs/spikes/coss-setup/`.
- **Description editor** (Q9, [report](../spikes/description-editor.md), decided 2026-12-12):
  **CodeMirror 6** as a Markdown source editor (`@codemirror/view` 6.44.3, `@codemirror/state`
  6.7.6, `@codemirror/lang-markdown` 6.5.3, `@codemirror/commands` 6.11.2,
  `@codemirror/language` 6.13.1, `@lezer/highlight` 1.2.5; MIT; 22 packages, 172.8 KB gzipped
  added to a React 19 page). The deciding property is that Markdown that was not edited is saved
  back byte for byte, so `SetDescription`'s text difference touches only text the user changed. In
  WebView2 (Edge 158) load then save returned all 12 fixture files unchanged for CodeMirror and for
  a plain `<textarea>`, and changed all 12 for Tiptap with `@tiptap/markdown` 3.35.2, which is
  ruled out (it also loses meaning: reference links, ordered task items, character references, raw
  HTML). CodeMirror is chosen over the textarea with a preview because it kept both the caret and
  the undo history when the text changed underneath the user (a minimal-diff change kept out of the
  undo history); the textarea lost the undo history. The editor is an editing engine, not a
  component library: coss ui has no editor primitive, and the editor sits in the same frame as the
  coss `Textarea` (border, ring, tokens), with its colours taken from the theme tokens so `.dark`
  restyles it without a remount. Conditions for the description section (#77): save with
  `state.sliceDoc()` and set `EditorState.lineSeparator` for a text whose line breaks are all CRLF
  (`doc.toString()` turns CRLF into LF), or normalise line endings in the command layer; apply
  external changes as a minimal change outside the undo history; give `.cm-content` an accessible
  name; load the editor as a lazy chunk.
- **Board drag and drop** (Q18, decided 2026-12-14): `@dnd-kit/core` 6.3.1 and
  `@dnd-kit/sortable` 10.0.0 (MIT; they bring `@dnd-kit/utilities` 3.2.2 and
  `@dnd-kit/accessibility` 3.1.1). Both declare `react >=16.8.0` as their peer, so React 19 is in
  range; the registry shows `core` last published on 2024-12-05 and `sortable` on 2024-12-04, so
  the pair is stable and not under active development. `@dnd-kit/react` 0.5.x (pre-1.0, open Strict Mode issue) and
  `@atlaskit/pragmatic-drag-and-drop` are not used. Checked: `board-dnd.test.tsx` mounts the board
  under `StrictMode` in Chromium and drives the pointer sensor with pointer events (same-column
  drops, cross-column drops, refusals, a drop on its way, a refetch under a drag); the end-to-end
  spec `e2e/board.e2e.ts` drags cards in the built app in WebView2 with pointer actions sent
  through WebDriver (press, move past the drag threshold, move onto the target, release) and reads
  the order again after a reload. Not checked: a physical mouse or touch drag in WebView2. The
  board is a `DndContext`, each column a drop target holding a `SortableContext`.
  Ranks belong to the whole project (`ReorderItem`), so a drop names the two cards shown next to
  the card, whatever lies between them in rank (cards a filter hides, items of other columns). A
  drop at the end of the loaded cards of a column with more pages reads the one card after them
  from the core when the card is let go and names it as the lower neighbour, so the card stays
  where it was dropped, before the cards that are not loaded; a column without more pages names
  the last card and nothing. A read that fails is a refused move: the card goes back to its place
  and the board shows the error. A drop in the column is one `ReorderItem`; a drop in another
  column is one `Batch` of `SetStatus` and `ReorderItem`, so one undo takes it back. Columns the
  workflow's allow-list forbids are not drop targets. The keyboard moves a card with Alt and an
  arrow and sends the same commands through the same code (`use-move-card.ts`).
- **Design guide:** how Keel uses the tokens and primitives (colour and the brand colour, type, size,
  marks, patterns) is specified in [`docs/design.md`](../design.md).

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
