# Spike: coss ui setup, design tokens and dark mode

- Item: #14 (M0), decision: [ADR-0009](../adr/0009-ui-stack.md)
- Date: 2026-12-09, Windows 11, Node 26.13.1, pnpm 12.26.0, shadcn CLI 4.24.1, skills CLI 1.10.1
- Verdict: **pass.** Tailwind v4 and the coss primitives run in the Tauri WebView2 window; the
  class-based dark mode switches at runtime, persists, and follows the OS in system mode; no Radix
  package is installed; the coss agent skills are in the repo as plain files.

## What was set up

| Part | Where |
|------|-------|
| Tailwind v4 (`tailwindcss`, `@tailwindcss/vite` 4.3.5) | `apps/desktop/vite.config.ts` plugin |
| `@/*` alias | `vite.config.ts` `resolve.alias`, `tsconfig.json` `paths` |
| shadcn config with the `@coss` registry | `apps/desktop/components.json` |
| coss primitives (55 files) | `apps/desktop/src/components/ui/` |
| Registry helpers | `src/lib/utils.ts` (`cn`), `src/hooks/use-media-query.ts` |
| Light and dark tokens, fonts, base styles | `src/styles/globals.css` |
| Theme state and switch | `src/lib/theme.ts`, `src/components/theme-provider.tsx`, `src/components/theme-switch.tsx` |
| Sample screen | `src/components/sample-screen.tsx`, rendered by `src/App.tsx` |
| Tests | `src/components/theme-switch.test.tsx`, `src/App.test.tsx` |
| Agent skills | `.claude/skills/coss/`, `.claude/skills/coss-particles/`, `skills-lock.json` |
| Screenshots and capture script | `docs/spikes/coss-setup/` |
| Provenance headers and license notices | top of each copied file, `THIRD_PARTY_NOTICES.md` |

## Commands

All from the repo root in Git Bash. `pnpm --dir` is used instead of `cd`, and `pnpm dlx` instead
of `npx`, because the app pins pnpm.

```bash
pnpm --dir apps/desktop add -D tailwindcss @tailwindcss/vite
#   + @tailwindcss/vite 4.3.5, + tailwindcss 4.3.5

# components.json written by hand (see below), src/styles/globals.css started as
# `@import "tailwindcss";`, then:
pnpm --dir apps/desktop dlx shadcn@latest add @coss/ui --dry-run
#   63 files, 5 deps (@base-ui/react, @daypicker/react, lucide-react, clsx, tailwind-merge),
#   20 CSS vars
pnpm --dir apps/desktop dlx shadcn@latest add @coss/ui -y
#   Created 63 files; updated src/styles/globals.css

pnpm --dir apps/desktop add class-variance-authority          # 0.7.1, see "Differences"
pnpm --dir apps/desktop add @fontsource-variable/inter @fontsource-variable/geist-mono   # 5.3.1

DO_NOT_TRACK=1 DISABLE_TELEMETRY=1 pnpm --dir . dlx skills@1.10.1 add cosscom/ui --list
#   Found 2 skills: coss, coss-particles
DO_NOT_TRACK=1 DISABLE_TELEMETRY=1 pnpm --dir . dlx skills@1.10.1 add cosscom/ui \
  --skill coss --skill coss-particles --agent claude-code --copy -y
#   ✓ coss (copied) → .claude/skills/coss
#   ✓ coss-particles (copied) → .claude/skills/coss-particles
```

`apps/desktop/components.json`: style `new-york`, `rsc: false`, `tsx: true`, CSS
`src/styles/globals.css`, base color `neutral`, CSS variables on, icon library `lucide`, aliases
`@/components`, `@/components/ui`, `@/lib`, `@/lib/utils`, `@/hooks`, and
`"registries": { "@coss": "https://coss.com/ui/r/{name}.json" }`.

The skills CLI wrote only `.claude/skills/coss/` (63 files), `.claude/skills/coss-particles/`
(1 file) and `skills-lock.json`: no symlinks (`find … -type l` counts 0), no `.agents/`
directory, nothing under `~/.claude` or `~/.agents` (home directory listing compared before and
after). `skills-lock.json` names `source: cosscom/ui`, `installMode: copy` and commit
`30e2d2bc4fdfa71087dd9d14cb309323023e7fd2` for both skills. To update them, run the same `add`
command again and review the diff. Do not use `skills install` to restore them:
`skills install --dry-run --frozen-lockfile` reports that it would restore into
`.agents/skills/` and link that to Claude Code. The CLI writes the skill files with CRLF line
endings; `.gitattributes` stores them as LF.

## Differences from the coss docs

1. **`@coss/style` is not usable as is in Vite.** It was applied to a throwaway copy of the app
   to see what it does. It adds:
   - the npm package `cn` (0.5.2), which is unrelated to the `cn` helper in `lib/utils.ts`;
   - `geist`, a Next.js font package, and `@import "geist";` in the CSS. The package's entry
     points are `next/font` JavaScript modules (`geist/font/*`), not CSS;
   - `html { @apply font-sans font-mono; }`, which sets the mono font on the whole page;
   - `--code-foreground: var(--code-foreground)` in `@theme inline` instead of
     `--color-code-foreground`;
   - `tw-animate-css`, which no coss component uses.

   Keel installs `@coss/ui` (the primitives) and writes the theme from the `@coss/style` values by
   hand.
2. **`class-variance-authority` is undeclared.** Ten components import it, but only `@coss/style`
   lists it. After `add @coss/ui` alone, `tsc` fails until it is added.
3. **The chat composer is left out.** `@coss/ui` includes `composer` (the chat UI input, listed
   under "Chat UI" in llms.txt rather than as a primitive). It brings four `lib/composer-*.ts`
   files and `hooks/use-composer-editor.ts`, fails `tsc` (`noUnusedLocals`) and fails eight
   `eslint-plugin-react-hooks` rules (refs during render, setState in effect, mutation of a hook
   value). Keel has no chat UI, so the six files were deleted after the install. Add it back with
   `shadcn add @coss/composer` if a chat input is ever needed, and fix or exempt the lint errors
   then.
4. **One local change to a copied component:** `SidebarMenuSkeleton` in `sidebar.tsx` computed
   its random width with `useMemo(() => Math.random() …)`, which fails `react-hooks/purity`. It
   now uses a lazy `useState` initializer (same behaviour, computed once per mount). Expect it in
   `shadcn add --diff @coss/sidebar`.
5. **Fonts.** The docs wire fonts through `next/font` in `layout.tsx`. In Vite the
   `@fontsource-variable/*` packages are imported in `globals.css`; Vite copies the `.woff2` files
   into `dist/assets/` and serves them from the app origin. `--font-sans` is
   `"Inter Variable", ui-sans-serif, system-ui, sans-serif`, `--font-heading` is
   `var(--font-sans)`, `--font-mono` is `"Geist Mono Variable", ui-monospace, monospace`. They sit
   in a plain `@theme` block (not `inline`), so they exist as CSS variables on `:root`.
6. **Next.js assumptions in the copied code.** Most components start with `"use client"`, which
   Vite ignores. `sidebar.tsx` stores its open state with the Cookie Store API
   (`cookieStore.set`); WebView2 has it (`typeof cookieStore` is `object`, `isSecureContext` is
   true on `http://localhost:1420`) and toggling the sidebar raised no rejection, but Keel should
   not keep UI state in cookies. Replace it when the real sidebar lands (M2).
7. **Root isolation.** As the coss styling guide asks, `App.tsx` wraps the screen in
   `relative isolate`, and `body` is `relative`.

## Token mapping

All values are the coss neutral theme, adopted as Keel's light and dark sets. Each raw token is a
CSS variable in `:root` (light) and `.dark`; `@theme inline` maps it to a Tailwind color so the
utility name follows the token name.

| Tokens | Tailwind utilities | Used for |
|--------|--------------------|----------|
| `--background`, `--foreground` | `bg-background`, `text-foreground` | page surface and text |
| `--card`, `--card-foreground`, `--popover`, `--popover-foreground` | `bg-card`, `bg-popover`, … | raised surfaces, menus, dialogs |
| `--primary`, `--primary-foreground`, `--secondary`, `--secondary-foreground` | `bg-primary`, … | buttons, badges |
| `--muted`, `--muted-foreground`, `--accent`, `--accent-foreground` | `bg-muted`, `bg-accent`, … | subdued text, hover states |
| `--destructive`, `--destructive-foreground`, `--info`, `--info-foreground`, `--success`, `--success-foreground`, `--warning`, `--warning-foreground` | `text-destructive-foreground`, `bg-info`, … | status colors (badges, toasts, alerts, field errors) |
| `--border`, `--input`, `--ring` | `border-border`, `border-input`, `ring-ring` | borders (alpha over the surface) and focus rings |
| `--chart-1` … `--chart-5` | `bg-chart-1`, … | chart series |
| `--code`, `--code-foreground`, `--code-highlight` | `bg-code`, … | code blocks |
| `--sidebar`, `--sidebar-foreground`, `--sidebar-primary`, `--sidebar-primary-foreground`, `--sidebar-accent`, `--sidebar-accent-foreground`, `--sidebar-border`, `--sidebar-ring` | `bg-sidebar`, … | sidebar |
| `--radius` | `rounded-sm` … `rounded-4xl` (`--radius-*` scale) | corner radii |
| `--font-sans`, `--font-heading`, `--font-mono` | `font-sans`, `font-heading`, `font-mono` | Inter, Inter, Geist Mono |

Dark mode is `@custom-variant dark (&:is(.dark *));`. The `dark` class sits on `<html>`, so
`dark:` utilities match everything below it. `:root` sets `color-scheme: light` and `.dark` sets
`color-scheme: dark`, so native scrollbars and form controls follow the theme.

## Theme switch

`ThemeProvider` holds `light`, `dark` or `system`. It reads the stored choice from `localStorage`
key `keel.theme` on start, subscribes to `matchMedia("(prefers-color-scheme: dark)")`, and toggles
`dark` on `document.documentElement` in a layout effect when the resolved theme changes. There is
no reload. `ThemeSwitch` is a coss `ToggleGroup` with Light, Dark and System, in the sidebar
footer. The command palette (Ctrl+K) has the same three commands.

Failure handling:

- `localStorage` throws on read, or holds an unknown value: system theme.
- `localStorage` throws on write: the theme still applies and a warning toast says it is not
  saved.
- No `matchMedia`: system resolves to light.

Each case has a Vitest test in `theme-switch.test.tsx`. Replacing the class toggle in
`applyResolvedTheme` with a no-op fails 7 of those 8 tests.

## Measured in WebView2

Method: `tauri dev` started with
`WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9333`, then
[`capture.mjs`](coss-setup/capture.mjs) drives the real window over the Chrome DevTools Protocol.
It uses mouse and key input (`Input.dispatchMouseEvent`, `Input.dispatchKeyEvent`), reads state
with `Runtime.evaluate`, and takes screenshots with `Page.captureScreenshot`. WebView2 reported
`Edg/158.0.0.0`, viewport 1280×800, device pixel ratio 1.25 (screenshots are 1600×1000).

```text
initial                    htmlClass 'dark', stored null    (OS is in dark mode; system mode)
light                      htmlClass '',     stored 'light', body rgb(255, 255, 255), colorScheme light
dark                       htmlClass 'dark', stored 'dark',  body color(srgb 0.087 0.087 0.087), colorScheme dark
system, OS dark (emulated) htmlClass 'dark', stored 'system'
system, OS light (emulated) htmlClass '',    stored 'system'
after reload, dark stored  htmlClass 'dark', stored 'dark'
fonts                      Inter Variable loaded, Geist Mono Variable loaded,
                           .woff2 requests only from http://localhost:1420
```

A `window` marker set before the first switch was still present after every theme change, so no
switch reloaded the page. It was gone only after the deliberate `Page.reload`. The OS change was
emulated with `Emulation.setEmulatedMedia` (`prefers-color-scheme`); the initial state shows the
real OS setting (dark) being followed. The script removes `keel.theme` when it finishes, which
leaves the dev WebView2 profile with no stored choice.

Screenshots (sidebar, buttons, badges, code font and toast in `*-sample`; menu, dialog and command
palette open in the others):

| Light | Dark |
|-------|------|
| ![light sample](coss-setup/light-sample.png) | ![dark sample](coss-setup/dark-sample.png) |
| ![light menu](coss-setup/light-menu.png) | ![dark menu](coss-setup/dark-menu.png) |
| ![light dialog](coss-setup/light-dialog.png) | ![dark dialog](coss-setup/dark-dialog.png) |
| ![light command palette](coss-setup/light-command.png) | ![dark command palette](coss-setup/dark-command.png) |

## Checks

- `pnpm --dir apps/desktop why @radix-ui/react-slot`: no output. `grep -c radix
  apps/desktop/pnpm-lock.yaml`: 0.
- `pnpm --dir apps/desktop run check`: typecheck, ESLint and Vitest pass (9 tests).
- `pnpm --dir apps/desktop build`: passes. The CSS is 237 kB (31 kB gzip) because Tailwind scans
  all 55 components. The JS is 561 kB (176 kB gzip), over Vite's 500 kB warning; code splitting
  comes with the router in M2.
- `pnpm --dir apps/desktop licenses list --prod`: MIT, ISC (`lucide-react`), Apache-2.0
  (`class-variance-authority`), OFL-1.1 (the two font packages). No GPL, AGPL or LGPL.

## Provenance and notices

Invariant 7 and [ADR-0011](../adr/0011-kaneo-visual-reference.md) §3 apply to the registry code:

- **Header per file.** Each of the 57 copied files (55 under `src/components/ui/`,
  `src/lib/utils.ts`, `src/hooks/use-media-query.ts`) starts with a comment naming `cosscom/ui`,
  commit `30e2d2bc4fdfa71087dd9d14cb309323023e7fd2`, the upstream path under
  `apps/ui/registry/default/`, the registry item, MIT with its copyright line, and the changes.
  In 54 files the change is the shadcn CLI's rewrite of `@/registry/default/*` imports to the app
  aliases; `form.tsx`, `utils.ts` and `use-media-query.ts` have no imports to rewrite and say
  "none"; `sidebar.tsx` also names the `SidebarMenuSkeleton` change ("Differences" 4). The header
  sits above `"use client"`, which is still a valid directive prologue; `tsc`, ESLint and Vitest
  pass with it.
- **How the commit was established.** On 2026-12-09 the registry JSON of each of the 57 items
  (`https://coss.com/ui/r/<name>.json`) was fetched, and the git blob hash of its `content`
  compared with the blob at `apps/ui/<path>` in `cosscom/ui` at `30e2d2bc…` (the head of `main`,
  last pushed 2026-12-04, and the commit `skills-lock.json` pins): all 57 match. Each file in the
  tree, without its header, equals that content after the alias rewrite, except the sidebar change.
- **`THIRD_PARTY_NOTICES.md`** at the repo root names the covered paths and holds the MIT text and
  copyright line from `LICENSE` of `cosscom/ui` at that commit (it also covers the agent skills),
  and the OFL-1.1 texts with copyright lines from the `LICENSE` files of the installed
  `@fontsource-variable/inter` and `@fontsource-variable/geist-mono` 5.3.1 packages.
- **Updating a component.** `shadcn add @coss/<name> --dry-run --diff <file>` shows the header as
  removed lines at the top of the diff, next to any upstream change (checked with `@coss/button`
  and shadcn 4.24.1). `add --overwrite` writes the registry file without it. After an update, put
  the header back from the previous version (`git diff` shows the removed lines), set the commit to
  the `cosscom/ui` commit whose blob matches what the registry now serves (compared as above; if
  none can be found, name the registry URL and the retrieval date instead), and update the changes
  line. A newly added component gets the same header and stays covered by the notices entry.

## Open points

- Sidebar state in cookies (see "Differences" 6).
