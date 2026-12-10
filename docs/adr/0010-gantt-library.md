# ADR-0010: Gantt library

- Status: accepted (DHTMLX Gantt Community, `dhtmlx-gantt` ≥ 10.0.0; measured on 10.1.1)
- Date: 2026-12-09
- Settled by: M0 spike "Choose the Gantt library" (`docs/issues/M0/08-spike-gantt-library.md`);
  report in [`docs/spikes/gantt-library.md`](../spikes/gantt-library.md), code in `spikes/gantt/`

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
Frappe Gantt (no grid, hierarchy or veto) and gantt-task-react (archived, React 18 only) were
dropped before the spike.

## Decision

**DHTMLX Gantt Community, `dhtmlx-gantt` ≥ 10.0.0** (the first MIT release; the registry lists
9.1.4, the last 9.x release, as GPL-2.0). The spike measured 10.1.1, whose package ships an MIT
`LICENSE.md`; Keel pins 10.1.1 or later. SVAR React Gantt is not used.

The spike built the same fixture (1,000 and 5,000 tasks, 3 levels, 0.97 finish-to-start links per
task) with both libraries in a Tauri shell on WebView2 and drove it with real mouse and wheel input.
Both are MIT at the measured versions, both pass the proposal's gates at 1,000 tasks (first
interactive ≤ 500 ms; no scroll frame longer than one missed vsync, 33.6 ms), and both can veto a drag, a resize or a
link creation, send it to a command and show only the command's answer, with no frame at the
pre-drag position:

| | SVAR React Gantt 2.8.5 | DHTMLX Gantt 10.1.1 |
|---|---|---|
| First interactive, 1,000 / 5,000 tasks (median of 7) | 154 / 693 ms | 38 / 74 ms |
| Scroll at 1,000 tasks, frames over 33 ms (5 runs) | 5 to 9 of ~795, each 33.5 to 33.6 ms | 0 |
| Veto, command, re-apply (move, resize, link; accepted, corrected and rejected answers) | pass | pass (with a microtask preview after the veto; without it the old position is painted for 2 frames) |
| Move and release arriving together (SVAR issue #36) | drag lost 10 of 10 times | registered 10 of 10 times |
| Grid row reorder vetoed at drop | row stays moved | order restored |
| 100 external changes keep scroll, selection, expanded rows | yes | yes |
| Runtime `.dark` switch without remount | yes, except the chart grid colour (read once at mount, hex only) | yes |
| Network | icon font from `cdn.svar.dev` unless disabled (then the tree icons are blank) | none |
| Runtime dependencies | 26 `@svar-ui/*` installs + `date-fns` 3.6.0 pinned | none |
| Added to the build, gzipped JS + CSS | 87 + 22 KB | 272 + 64 KB |

DHTMLX is chosen because each SVAR finding in rows four to eight is a lost user edit, a chart that
stops showing the core's state, or a theming or network gap Keel would have to patch around. DHTMLX
has none of them and is faster at every size measured. Its costs are a larger bundle and an
imperative mount.

## Consequences

- The Gantt view mounts DHTMLX imperatively inside a React component: `Gantt.getGanttInstance()`
  per mount, `destructor()` on unmount (10 mount/unmount cycles left the DOM clean and retained
  2.0 MB of heap in the spike). The official React wrapper is a paid product and is not used.
- The spike routed three user edits through a command round trip: a bar move and a resize
  (cancelled in `onBeforeTaskChanged`) and a link creation (`onBeforeLinkAdd`). A grid row reorder
  was intercepted and vetoed in `onBeforeRowDragEnd` and its proposal recorded, but not sent as a
  command. The view must route all four edits through a command and write the answer (accepted,
  corrected or rejected) back with `updateTask` / `addLink`; sending the reorder and applying its
  answer is still to be built and tested with the Gantt view. After a cancelled drag the view shows
  the dropped dates until the answer arrives, put back in a microtask before the frame is painted.
- Those hooks do not cover every edit. With DHTMLX's defaults the spike found four more that change
  the chart's data with no command sent (`spikes/gantt/edit-paths.mjs`, real input in the spike
  window): double-clicking a link and confirming DHTMLX's dialog deletes the link; double-clicking a
  bar opens DHTMLX's lightbox, whose Delete removes the task and whose Save writes the edited fields
  into it; dragging the progress knob changes the progress (`onBeforeTaskChanged` with mode
  `"progress"`, which the spike's adapter lets through). Inline grid editors and the
  `keyboard_navigation` plugin (its Delete and Enter keys open the same confirm and lightbox) add
  more once they are turned on. The view must close each path, either by turning it off or by
  vetoing it in its own cancelable event and sending it as a core command:
  - Set `details_on_dblclick` to `false` (default `true`) and cancel `onBeforeLightbox`, so the
    lightbox never opens. Vetoing its Save in `onBeforeTaskUpdate` is not enough: the lightbox
    writes the fields into the task object before `updateTask` fires that event.
  - Cancel `onLinkDblClick`; no config option turns the link-delete double-click off (only that
    event or a read-only link stops it).
  - Set `drag_progress` to `false`, or veto mode `"progress"` in `onBeforeTaskChanged` like a move.
  - Veto `onBeforeTaskDelete`, `onBeforeLinkDelete`, `onBeforeTaskAdd` and `onBeforeLinkAdd` for
    every change the view is not itself writing from a core answer.
  - Turn on inline editors only with their `onBeforeEditStart` / `onBeforeSave` vetoed and routed
    the same way, and the `keyboard_navigation` plugin only with its Delete and Enter shortcuts
    replaced (`removeShortcut`).

  These are the paths the spike found, not a complete list: when M4 builds the view it must check
  every cancelable `onBefore…` event of the version it ships (10.1.1 names 49) and every edit
  DHTMLX enables by default.
- DHTMLX's built-in lightbox, confirm and message UI are not used. Dialogs and editors come from
  coss ui ([ADR-0009](0009-ui-stack.md)) and send core commands.
- Theming maps Keel's tokens onto DHTMLX's base `--dhx-gantt-*` variables on `:root`, where DHTMLX
  derives the others. The font variable stays mapped to Keel's font, because DHTMLX's own `Inter`
  face loads from `fonts.gstatic.com`.
- DHTMLX adds about 336 KB gzipped; the Gantt view is loaded as its own chunk.
- Undo/redo for Gantt edits comes from Keel's own command history, not the library (paid in both).
- Auto-scheduling, critical path, baselines and grouping are not in the Community edition; if Keel
  needs them, it implements them in the core or revisits the license question.
- The CI license check (#13) must keep `dhtmlx-gantt` at 10.0.0 or later.

## References

- SVAR: <https://svar.dev/react/gantt/>, pricing <https://svar.dev/react/gantt/pricing>, license
  <https://github.com/svar-widgets/react-gantt/blob/master/license.txt>, drag issue #36
  <https://github.com/svar-widgets/react-gantt/issues/36>
- DHTMLX: licensing <https://dhtmlx.com/docs/products/licenses.shtml>, MIT announcement
  <https://dhtmlx.com/blog/meet-dhtmlx-gantt-community-edition-mit-license/>, editions
  <https://docs.dhtmlx.com/gantt/guides/editions-comparison/>
- Frappe Gantt: <https://github.com/frappe/gantt>
- gantt-task-react: <https://github.com/MaTeMaTuK/gantt-task-react>
- Spike report with method, raw output and screenshots:
  [`docs/spikes/gantt-library.md`](../spikes/gantt-library.md)
