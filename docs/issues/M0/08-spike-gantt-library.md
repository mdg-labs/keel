---
id: M0-08
title: Choose the Gantt library
type: spike
areas: [ui]
risk: false
milestone: M0 – Foundation
parent: M0
blocked_by: [M0-06]
---

## Original report

From the kickoff brief, fixed decision 8:

> **Gantt:** The candidate is SVAR React Gantt (MIT core). Alternatives for the spike are Frappe
> Gantt and gantt-task-react, plus DHTMLX Gantt if the license fits (sources conflict: MIT community
> edition vs. GPLv2, please clarify). Criteria: license, dependencies, drag and drop, performance
> from about 1,000 tasks, theming that matches coss including dark mode.

## Summary

Builds the same Gantt fixture with SVAR React Gantt and DHTMLX Gantt Community inside the Tauri
app on WebView2, measures load, scroll, drag round trips through a command, and dark-mode theming
with Keel's tokens, and records the verdict, moving ADR-0010 to `accepted`.

## Design references

ADR-0010 (research table, candidates, decision criteria); ADR-0004 (the chart emits change requests,
the core owns data); ADR-0009 (tokens, dark mode); `CLAUDE.md` invariant 5 (licenses).

## Current state

Nothing yet. The themed app comes from M0-06. ADR-0010 is `proposed`; Frappe Gantt (no grid,
hierarchy or veto) and gantt-task-react (archived, React 18 peer) are already dropped there.

## Upstream / reference context

- SVAR React Gantt 2.8.5: MIT since 2.4.x (GPL-3.0 before); undo/redo, baselines,
  auto-scheduling, critical path and export are PRO; `--wx-*` CSS variables, Willow/WillowDark;
  `api.intercept` / `api.exec(…, { eventSource: "remote" })`; pins `date-fns` 3.6.0; open issues
  #36 (drag lost on fast mouseup, React 19) and #10 (scroll freeze).
- DHTMLX Gantt 10.1.1: Community Edition MIT since 10.0.0 (GPL-2.0 for ≤ 9.x); React wrapper is
  PRO, so it mounts imperatively in `useEffect`; `--dhx-gantt-*` variables; cancelable
  `onBeforeTaskChanged` / `onBeforeLinkAdd`.

## Acceptance criteria

- [ ] `spikes/gantt/` (a standalone Vite project loaded by a minimal Tauri shell of its own, so
      nothing is added to `apps/desktop`) renders the same fixture with each library: 1,000 and 5,000 tasks, 3 levels, ~1
      finish-to-start link per task.
- [ ] Measured in the Tauri app on Windows (WebView2), recorded with method and raw numbers: time
      to first interactive at 1,000 and 5,000 tasks (`performance.now()` marks); scroll smoothness at
      1,000 tasks from a scripted scroll that logs `requestAnimationFrame` intervals (frames over
      33 ms counted as dropped), so the run is repeatable without a person at DevTools; retained JS heap after 10 mount/unmount cycles; added gzipped
      JS and CSS in the Vite build, including any duplicate `date-fns`.
- [ ] Command round trip per library: a bar drag, a resize and a link creation are vetoed in the
      library hook, sent to a mock Tauri command that echoes a result after 20 ms, and re-applied;
      recorded from a per-frame log of the bar's position: the bar never renders at its pre-drag
      position between drop and re-apply (no snap-back); SVAR issue #36 not reproducible (or
      reproduced and noted).
- [ ] 100 externally applied changes keep scroll position, selection and expanded state.
- [ ] Dark mode: Keel's tokens mapped to `--wx-*` and `--dhx-gantt-*`; toggling the `.dark` class
      at runtime restyles the chart without remount; screenshots of both themes per library in
      `docs/spikes/gantt-library/`.
- [ ] Free-edition gaps checked and recorded: link types besides finish-to-start, grid row reorder.
- [ ] Pass/kill criteria from ADR-0010 applied: first interactive ≤ 500 ms and no visible scroll
      jank at 1,000 tasks; a library that cannot veto and re-apply cleanly is rejected.
- [ ] `docs/spikes/gantt-library.md` reports everything above with a verdict; ADR-0010 becomes
      `accepted` naming the library and its minimum version (`@svar-ui/react-gantt` ≥ 2.4.3 or
      `dhtmlx-gantt` ≥ 10.0.0), or stays `proposed` with "no verdict, missing X"; Q4 records the
      answer.
- [ ] `apps/desktop/package.json` is unchanged by this item.

## Out of scope

- The production Gantt view, dependencies model and scheduling (M4).
- The CI license check itself (M0-05).

## Scope hint

`spikes/gantt/`, `docs/spikes/gantt-library.md`, `docs/adr/0010-gantt-library.md`,
`docs/open-questions.md` · ~900 changed lines (spike code and report) · Expected files: 14
reviewable (`spikes/gantt/package.json`, `spikes/gantt/src/*` (~8), report, ADR, open questions)
