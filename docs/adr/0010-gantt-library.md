# ADR-0010: Gantt library

- Status: proposed
- Date: 2026-12-09
- Settled by: M0 spike "Choose the Gantt library" (`docs/issues/M0/08-spike-gantt-library.md`)

## Context

M4 adds a Gantt view with dependencies. Criteria: license, dependencies, drag and drop, performance
from about 1,000 tasks, theming that matches coss including dark mode, and fitting the single write
path: the chart must emit change requests that go through core commands rather than owning the data
([ADR-0004](0004-single-write-path.md)).

Research on 2026-12-09:

| | SVAR React Gantt 2.8.5 | DHTMLX Gantt 10.1.1 Community | Frappe Gantt 1.2.2 | gantt-task-react 0.3.9 |
|---|---|---|---|---|
| License | **MIT since 2.4.x** (Dec 2025; GPL-3.0 before) | **MIT since 10.0.0** (Jun 2026; GPL-2.0 for ≤ 9.x) | MIT | MIT |
| Paid-only (relevant) | undo/redo, baselines, auto-scheduling, critical path, export, calendars | undo/redo, baselines, auto-scheduling, critical path, grouping, official React wrapper | – | – |
| Dependencies | 16 `@svar-ui/*` packages + `date-fns` pinned 3.6.0; React ≥ 18 | none (imperative, mounted in `useEffect`) | none (vanilla SVG) | none; peer `react ^18` |
| Drag and drop | move, resize, progress, link creation, grid row reorder | move, resize, progress, link creation (4 types) | move, resize, progress; no link creation, no grid/hierarchy | move, resize, progress |
| ~1k tasks | virtualized; vendor: 72 ms load at 1k, 30 fps scroll at 10k | smart rendering; vendor benchmark fastest at 1k/10k | no virtualization; 5–6 s at 5k reported | unknown |
| Theming | `--wx-*` CSS variables, Willow / WillowDark | `--dhx-gantt-*` CSS variables, dark skin | `--g-*` variables, dark theme | props only |
| Controlled-data fit | `api.intercept` → veto → command → `api.exec(…, eventSource "remote")` | cancelable `onBefore*` events, custom DataProcessor | poor: mutates before events, no veto | good (veto callbacks) |
| Maintenance | very active, small community | very active | slowing | **archived** (Sep 2026) |

The DHTMLX license conflict in older sources is explained by version: ≤ 9.x is GPL-2.0, ≥ 10.0.0
Community is MIT. GPL code would not be acceptable in the shipped app (CLAUDE.md invariant 5).

## Decision (proposed)

**SVAR React Gantt** stays the candidate (native React, MIT core with links, DnD and dark theme).
**DHTMLX Gantt Community ≥ 10.0.0** is the main alternative. Frappe Gantt and gantt-task-react are
dropped from the spike: Frappe has no grid, hierarchy or veto; gantt-task-react is archived and
React 18-only.

The spike builds the same fixture for SVAR and DHTMLX inside the Tauri app on Windows (WebView2)
and decides on:

- load and scroll at 1,000 and 5,000 tasks (3 levels, ~1 link per task): first interactive ≤ 500 ms
  at 1,000 tasks, scrolling without visible jank at 1,000 tasks;
- the command round trip: a drag or link edit is vetoed, sent as a Tauri command, and re-applied
  from the result without flicker or snap-back; 100 externally applied changes keep scroll,
  selection and expand state;
- dark mode switch at runtime without remount, using Keel's tokens;
- free-edition gaps: link types other than finish-to-start, row reorder;
- bundle size and duplicate `date-fns`;
- license check: versions pinned (`@svar-ui/react-gantt` ≥ 2.4.3, `dhtmlx-gantt` ≥ 10.0.0) and a
  CI license check that rejects GPL/AGPL packages.

## Consequences

- Undo/redo for Gantt edits comes from Keel's own command history, not the library (paid in both).
- Auto-scheduling and critical path are not in the free editions; if Keel needs them, it implements
  them in the core or revisits the license question.

## References

- SVAR: <https://svar.dev/react/gantt/>, pricing <https://svar.dev/react/gantt/pricing>, license
  <https://github.com/svar-widgets/react-gantt/blob/master/license.txt>
- DHTMLX: licensing <https://dhtmlx.com/docs/products/licenses.shtml>, MIT announcement
  <https://dhtmlx.com/blog/meet-dhtmlx-gantt-community-edition-mit-license/>, editions
  <https://docs.dhtmlx.com/gantt/guides/editions-comparison/>
- Frappe Gantt: <https://github.com/frappe/gantt>
- gantt-task-react: <https://github.com/MaTeMaTuK/gantt-task-react>
