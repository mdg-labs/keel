---
id: M0-06
title: Set up coss ui, design tokens and dark mode in the app
type: spike
areas: [ui]
risk: false
milestone: M0 – Foundation
parent: M0
blocked_by: [M0-02]
---

## Original report

From the kickoff brief, fixed decision 7:

> **UI stack:** Tailwind v4, components from **coss ui** (built on Base UI). No Radix, no second
> component library. Bring the coss agent skill and coss's `llms.txt` into the repo or the
> CLAUDE.md (verify how to obtain them).

From `docs/roadmap.md`, M0 spikes:

> Tauri + coss ui setup with design tokens and dark mode (ADR-0009).

## Summary

Installs Tailwind v4 and coss ui into the desktop app, defines Keel's light and dark design
tokens, proves a class-based dark-mode switch inside WebView2, installs the coss agent skills, and
records how it was done in ADR-0009.

## Design references

ADR-0009 (stack, tokens, agent guidance, Drawer over Sheet); ADR-0011 (Kaneo as visual
reference); `CLAUDE.md` "UI work" and invariant 4.

## Current state

Nothing yet. The React app comes from M0-02. ADR-0009 is `accepted` with "design-token and setup
details filled in by the M0 coss setup spike".

## Upstream / reference context

- coss ui (<https://coss.com/ui>, MIT, repo `cosscom/ui`; the old `cosscom/coss` returns 404) ships
  components as source through the shadcn CLI registry `@coss` (`https://coss.com/ui/r/{name}.json`):
  `npx shadcn@latest add @coss/ui` (all primitives), `@coss/style` (theme, sidebar, fonts),
  `@coss/<name>` (one component); `--dry-run`, `--diff`, `--view` preview changes.
- Requires Tailwind v4 and `@base-ui/react` (1.9.0). Tokens use shadcn names plus `--info`,
  `--success`, `--warning`, `--destructive-foreground`; dark mode is
  `@custom-variant dark (&:is(.dark *))` plus a `.dark { … }` block.
- `@coss/fonts` configures fonts in a Next.js `layout.tsx`; in Vite they must be wired by hand.
- Agent skills `coss` and `coss-particles`: `npx skills add cosscom/ui` (the `skills` CLI needs
  Node ≥ 22.20; symlinks by default, `--copy` writes real files). llms.txt:
  <https://coss.com/ui/llms.txt>.

## Acceptance criteria

- [ ] Tailwind v4 via `@tailwindcss/vite` and the coss primitives (`@coss/ui`) are installed in
      `apps/desktop`; `apps/desktop/components.json` maps `@coss` to the registry URL; components
      live in `apps/desktop/src/components/ui/`.
- [ ] `apps/desktop/src/styles/globals.css` defines Keel's light and dark token sets (all coss
      token names, including sidebar and chart sets) and the `.dark` custom variant; fonts are
      loaded locally (no network fetch at runtime) and set through `--font-sans`, `--font-mono`,
      `--font-heading`.
- [ ] A theme switch (light / dark / system) toggles the `.dark` class on `<html>` at runtime
      without reload, persists the choice in `localStorage`, and follows the OS setting in
      "system" mode.
- [ ] Measured and recorded in the report: the app's WebView2 window renders a sample screen
      (sidebar, button, dialog, menu, toast, command palette) in both themes; screenshots of both
      themes are in `docs/spikes/coss-setup/`.
- [ ] No `@radix-ui/*` package appears in `pnpm --dir apps/desktop why @radix-ui/react-slot`
      or the lockfile.
- [ ] The coss skills are installed for Claude Code as real files (not symlinks) under
      `.claude/skills/coss/` and `.claude/skills/coss-particles/`, with the command used recorded;
      `skills-lock.json` (if created) names `cosscom/ui` as source.
- [ ] `CLAUDE.md` "UI work" points to the installed skills and <https://coss.com/ui/llms.txt>.
- [ ] `docs/spikes/coss-setup.md` records the commands run, what differed from the coss docs
      (fonts, Next.js assumptions), and the token mapping; ADR-0009 gains an "Implementation notes"
      section with the result.
- [ ] Reachable via: `pnpm --dir apps/desktop tauri dev` shows the themed sample screen and the
      theme switch works.
- [ ] `pnpm --dir apps/desktop run check` passes, including a Vitest test that the theme switch
      sets and removes the `.dark` class.

## Out of scope

- Real views and navigation (M2); the Gantt theme mapping (M0-08).
- Screenshot regression tests in CI (M2).

## Scope hint

`apps/desktop/components.json`, `apps/desktop/src/components/ui/`, `apps/desktop/src/styles/`,
`apps/desktop/src/App.tsx`, `apps/desktop/package.json`, `apps/desktop/vite.config.ts`,
`.claude/skills/coss/`, `.claude/skills/coss-particles/`, `CLAUDE.md`,
`docs/adr/0009-ui-stack.md`, `docs/spikes/coss-setup.md` · ~600 changed lines excluding copied
registry components and skills · Expected files: 15 reviewable (config, styles, theme switch,
sample screen, test, CLAUDE.md, ADR, report; registry components under
`src/components/ui/` counted ~55 more if not path-filtered)
