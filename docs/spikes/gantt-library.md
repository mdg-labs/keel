# Spike: Gantt library, SVAR React Gantt or DHTMLX Gantt

- Item: #16 (M0), decision: [ADR-0010](../adr/0010-gantt-library.md), Q4 in
  [open questions](../open-questions.md)
- Code: `spikes/gantt/` (standalone Vite project and its own minimal Tauri shell; nothing is added
  to `apps/desktop`)
- Date: 2026-12-09, Windows 11 Pro 10.0.26300, WebView2 158.0.4370.61 (`Edg/158.0.0.0`), Node
  26.13.1, pnpm 12.26.0, rustc 1.100.1

## Verdict

**DHTMLX Gantt Community, `dhtmlx-gantt` 10.1.1 (MIT from 10.0.0).** Both libraries are MIT at the
measured versions and both pass the numeric gates of ADR-0010 at 1,000 tasks, and both can veto a
bar move, a resize and a link creation, send it to a command and show only the command's answer.
DHTMLX is chosen because SVAR showed four defects the core-owns-the-data model cannot live with or
must work around, and DHTMLX none of them:

1. **SVAR drops fast drags.** SVAR issue #36 reproduces: a drag whose move and release arrive
   together was lost 10 of 10 times (no change request, the bar returns), against 0 of 10 lost when
   the release waits 50 ms. DHTMLX registered 10 of 10 in both cases.
2. **SVAR applies a grid row reorder during the drag.** Vetoing the final `move-task` leaves the row
   at its new place (`[1,2,3,4,6,7,5,…]` after the veto), so the chart no longer shows the core's
   order. DHTMLX's `onBeforeRowDragEnd` veto restores the order.
3. **SVAR scales worse:** 693 ms to interactive at 5,000 tasks (DHTMLX 74 ms), and 2 to 9 frames of
   33.5 ms in every scroll run (DHTMLX none).
4. **SVAR's theming is not fully token-driven:** the tree toggle icons are an icon font that Willow
   loads from `cdn.svar.dev` (off, they are blank), and the chart grid colour is read once at mount
   and must be a hex value.

The price is size: DHTMLX adds 336 KB gzipped (272 KB JS, 64 KB CSS) against SVAR's 109 KB, and it
has no free React wrapper (it mounts imperatively, which worked for 10 mount/unmount cycles).
The veto hooks measured here are not DHTMLX's only edit paths: by default its lightbox, its link
double-click and its progress drag change the chart's data without them, and the Gantt view must
turn each off or veto it ("Edit paths outside the veto hooks", "Consequences for M4").

| Criterion (ADR-0010, item #16) | SVAR React Gantt 2.8.5 | DHTMLX Gantt 10.1.1 Community |
|---|---|---|
| License of the measured version | MIT (`license.txt`, XB Software 2025); MIT from 2.4.3, 2.3.4 is GPL-3.0 | MIT (`LICENSE.md`, XB Software 2026); MIT from 10.0.0, 9.1.4 (the last 9.x) is GPL-2.0 |
| Runtime dependencies added | 26 `@svar-ui/*` installs (25 names, `lib-dom` twice) + `date-fns` 3.6.0, all MIT | none |
| First interactive, 1,000 tasks (limit 500 ms) | **154 ms** median (144 to 183). Pass | **38 ms** median (35 to 55). Pass |
| First interactive, 5,000 tasks | 693 ms (666 to 699) | 74 ms (67 to 78) |
| Scroll, 1,000 tasks, frames over 33 ms | 5 to 9 per run of ~795 frames, each 33.5 to 33.6 ms, none over 50 ms | 0 in every run, max 17 ms |
| Veto → command → re-apply: move, resize, link | Pass, no snap-back frame; failure and adjusted answers end at the core's value | Pass, no snap-back frame with the adapter's pending preview (2 snap-back frames without it); failure and adjusted answers end at the core's value |
| SVAR issue #36 | **Reproduced**: 0/10 fast drags registered | n/a: 10/10 fast drags registered |
| 100 external changes keep scroll, selection, expanded rows | Pass (one per task and all in one task) | Pass (both) |
| `.dark` at runtime restyles without remount | Pass, except the chart's cell grid colour (read once at mount) | Pass |
| Link types besides finish-to-start | All four render from the core; UI creates s2s, e2e, e2s (two clicks) | All four render from the core; UI creates s2s, e2e, e2s (drag) |
| Grid row reorder | Yes, but the veto at drop does not restore the order | Yes (`order_branch`), veto at drop restores the order |
| Retained heap after 10 mount/unmount cycles | +2.1 to 3.0 MB | +2.0 MB |
| Added gzipped JS + CSS | 87.1 KB + 22.3 KB (date-fns 6.3 KB of the JS) | 271.6 KB + 64.0 KB |
| Network requests | none with `fonts={false}`; the default loads fonts and icons from `cdn.svar.dev` | none (Keel's font overrides the `Inter` face that points at `fonts.gstatic.com`) |

The host was shared with other agents' builds and test runs during every measurement. Timings are
repeated (7 loads, 5 scroll runs, 3 heap runs per configuration) and given as median and range; the
verdict does not rest on a margin that this noise could close.

## Setup

### What was built

| Part | Where |
|------|-------|
| Seeded fixture: `n` tasks, 3 levels (1 % projects, 9 % groups, 90 % leaves), 0.97 finish-to-start links per task | `spikes/gantt/src/fixture.ts` |
| Harness: mock-command call with timings, per-frame log, mount timing, `window.spike` API for the driver | `src/harness.ts`, `src/main.tsx` |
| SVAR adapter (`<Willow fonts={false}><Gantt …>`, `api.intercept`, `api.exec(…, { eventSource: "remote" })`) | `src/svar.tsx` |
| DHTMLX adapter (`Gantt.getGanttInstance()` in `useEffect`, `onBeforeTaskChanged`, `onBeforeLinkAdd`, `onBeforeRowDragEnd`, `destructor()` on unmount) | `src/dhtmlx.tsx` |
| Keel tokens (copied from `apps/desktop/src/styles/globals.css` at `fa1cfcf`) and their mapping to `--wx-*` and `--dhx-gantt-*` | `src/theme.css` |
| Tauri shell: bundle id `dev.mdg-labs.keel-gantt-spike`, binary `keel-gantt-spike`, WebView2 profile in `src-tauri/target/debug/webview2-profile`, mock command `apply_change` | `spikes/gantt/src-tauri/` |
| Driver (CDP: real mouse and wheel input, `Runtime.evaluate`, `HeapProfiler.collectGarbage`, `Page.captureScreenshot`) | `spikes/gantt/measure.mjs` |
| Build, start, measure, stop | `spikes/gantt/run.sh` |
| DHTMLX default edit paths outside the adapter's hooks (CDP, real mouse input) | `spikes/gantt/edit-paths.mjs` |

Both charts get the same fixture and the same geometry: 3 grid columns (task name, start date,
duration), 36 px rows, 30 px day cells, a month and a day scale, all rows expanded, 1280 × 800
window at device pixel ratio 1.25. The library chunk is loaded with `import()`, so each page holds
only one library. Measurements run against the production build served by `vite preview` on port
1547; the shell is a debug build (the Rust side only hosts the window and the mock command).

The mock command (`src-tauri/src/main.rs`) sleeps 20 ms and then answers `echo` (the change as
sent), `adjust` (accepted, but `start` and `end` one day later, standing in for a core that corrects
a request) or `fail` (an error). Every adapter hook returns `false` for user edits, sends the change
through `invoke("apply_change")`, and writes only the answer back: the new dates or link on
success, the dates from before the drag on failure. The adapters translate only what the spike
measures (bar moves, resizes, links, and grid row moves, which are recorded and vetoed); other edits
such as a progress drag or SVAR's task editor pass through to the library untouched (see "Edit
paths outside the veto hooks").

### Commands

From the repository root in Git Bash:

```bash
bash spikes/gantt/run.sh            # all tests; or: bash spikes/gantt/run.sh load scroll
#   pnpm --dir spikes/gantt install --frozen-lockfile
#   pnpm --dir spikes/gantt run build                     (tsc --noEmit, vite build)
#   cargo build --manifest-path spikes/gantt/src-tauri/Cargo.toml
#   pnpm --dir spikes/gantt exec vite preview &           (port 1547)
#   WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9547 \
#     spikes/gantt/src-tauri/target/debug/keel-gantt-spike.exe &
#   node spikes/gantt/measure.mjs 9547 [tests]
#   both process trees stopped with taskkill //PID <windows pid> //T //F
node spikes/gantt/edit-paths.mjs 9547   # with preview and shell started as above

pnpm --dir spikes/gantt list --prod --depth Infinity --parseable    # dependency list below
pnpm view dhtmlx-gantt@9 version license    # 9.1.4, GPL-2.0 (the last 9.x release)
pnpm view dhtmlx-gantt@10.0.0 license       # MIT   (published 2026-06-11)
pnpm view @svar-ui/react-gantt@2.3.4 license   # GPL-3.0
pnpm view @svar-ui/react-gantt@2.4.3 license   # MIT   (published 2025-12-22; no 2.4.0 to 2.4.2 exist)
```

### Method per test (`measure.mjs`)

- **load:** a fresh page per run, 7 runs per library and size. *Mount to interactive* runs from
  just before the chart component is mounted (fixture already in memory) until the library reports
  every task and link, bars and grid rows are in the DOM, one animation frame has run and a task
  queued after it has run. *Navigation to interactive* is the same end point from navigation start
  (includes loading and parsing the library chunk). The script fails unless the library holds
  exactly `n` tasks and `0.97 n` links. Both libraries virtualize: the rendered rows are 23 (SVAR)
  and 20 (DHTMLX), the rendered bars 23 and 14, so the times are for the whole data set, a
  virtualized view. Long tasks (`PerformanceObserver`) in the second after the end point are
  recorded (there were none). After the first run of each configuration a real click on task 3's
  grid row must select it.
- **scroll:** 200 `mouseWheel` events (`deltaY` 100) over the timeline, 16 ms apart, while the page
  logs every `requestAnimationFrame` timestamp and the library's scroll offset. Only the frames
  between the first and last change of the offset count. The run fails unless the offset reached
  90 % of the target (20,000 px) and the row under the top of the grid is the one at that offset
  (not blank). Frames over 33 ms count as dropped. SVAR scrolls natively (20,000 px, smooth-scroll
  animation, ~13.8 s of motion); DHTMLX handles the wheel itself (90.4 px per event, 18,080 px,
  ~10.1 s), so the two runs are not the same distance.
- **heap:** page with `mount=manual`; `HeapProfiler.collectGarbage` three times before every
  `Runtime.getHeapUsage`; before the first mount, while mounted, after one cycle, after ten.
- **roundtrip:** real drags (press, 10 moves 16 ms apart, release) on task bars with the mode set
  to echo, adjust or fail. The page logs the probed bar's box every frame twice: in the rAF callback
  and in the first task after the frame. A *snap-back sample* is one taken after the mouse release
  and before the answer was applied in which the bar is at its pre-drag box (±2 px). The script
  fails unless exactly one command was sent, the request matches the drag, and the library's dates
  and the bar's box afterwards match the answer. Links: SVAR creates a link with two clicks (source
  handle, then target handle), DHTMLX with a drag between handles. The issue #36 check presses on a
  bar, then sends the move and the release without waiting for the first to be handled (*fast*), or
  with 50 ms between them (*slow*), 10 times each.
- **external:** scroll to row 100, select task 105, collapse three groups (one in view, two far
  below), then apply 100 date changes (+1 day) through the adapters' core-answer path: once one per
  task (`setTimeout(0)` between), once all in one task. The script fails unless all 100 changes are
  in the library and the selected task's bar moved by one cell.
- **theme:** toggles `.dark` on `<html>`; fails unless the chart object, its root element and the
  mount count are unchanged and the chart background, bar colour and row text colour all changed.
  Screenshots before and after.
- **gaps:** links drawn in the UI from start to start and end to end, links of type s2s, e2e and s2e
  applied from the core, and a grid row drag of task 5 by 2.5 rows (vetoed at drop by both
  adapters).
- **network:** origins of all resource timing entries and all `<link href>` after load.
- **bundle:** `vite build` with a manifest; everything reachable only from a library's dynamic entry
  is that library's addition, gzipped with Node's `zlib.gzipSync` (default level). `date-fns` is put
  in its own chunk (`codeSplitting` group) to measure it.

## Results

### Raw output

The run recorded here (`bash spikes/gantt/run.sh`, all tests, exit 0), as printed:

```text
{"test":"bundle","part":"base (React, harness, Keel tokens, both theme mappings)","files":[{"file":"assets/index-BKJJeO9-.js","raw":211978,"gzip":66363},{"file":"assets/index-DslK7wvZ.css","raw":17350,"gzip":4149},{"file":"assets/jsx-runtime-CW8-t25h.js","raw":11240,"gzip":4409},{"file":"assets/react-dom-eJK-5PD2.js","raw":3864,"gzip":1394}],"js":{"raw":227082,"gzip":72166},"css":{"raw":17350,"gzip":4149}}
{"test":"bundle","lib":"svar","added":[{"file":"assets/svar-B2JC1ufj.js","raw":254046,"gzip":80787},{"file":"assets/svar-CEzg91x1.css","raw":161773,"gzip":22341},{"file":"assets/date-fns-fOdhKZy4.js","raw":22279,"gzip":6300}],"js":{"raw":276325,"gzip":87087},"css":{"raw":161773,"gzip":22341},"dateFns":{"raw":22279,"gzip":6300}}
{"test":"bundle","lib":"dhtmlx","added":[{"file":"assets/dhtmlx-CZTMEQ6f.js","raw":1113835,"gzip":271551},{"file":"assets/dhtmlx-UC6eKU5O.css","raw":205518,"gzip":64035}],"js":{"raw":1113835,"gzip":271551},"css":{"raw":205518,"gzip":64035},"dateFns":{"raw":0,"gzip":0}}
{"test":"environment","userAgent":"Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36 Edg/158.0.0.0","devicePixelRatio":1.25,"viewport":[1280,800]}
{"test":"load","lib":"svar","n":1000,"mountToInteractiveMs":{"median":154.4,"min":144.3,"max":183.2,"raw":[144.3,147.7,147.8,154.4,183.2,159,164]},"navigationToInteractiveMs":{"median":187.9,"min":177.5,"max":215.9,"raw":[187.9,177.5,178.5,179.9,215.9,196.5,192.9]},"mountToFirstBarsMs":[30.7,33.3,32.7,29.8,33.8,32.6,37.2],"renderedRows":23,"renderedBars":23,"longTasksAfterInteractive":[[],[],[],[],[],[],[]],"clickSelectsRow":true}
{"test":"load","lib":"svar","n":5000,"mountToInteractiveMs":{"median":692.8,"min":666.1,"max":699,"raw":[693.6,699,694.7,673.8,692.8,666.1,682.6]},"navigationToInteractiveMs":{"median":719,"min":695.4,"max":724.3,"raw":[719,724.3,724.2,702.6,721.9,695.4,711.8]},"mountToFirstBarsMs":[118.2,118,110.8,105.1,109.3,100.7,105.2],"renderedRows":23,"renderedBars":23,"longTasksAfterInteractive":[[],[],[],[],[],[],[]],"clickSelectsRow":true}
{"test":"load","lib":"dhtmlx","n":1000,"mountToInteractiveMs":{"median":38.3,"min":34.5,"max":55.4,"raw":[55.4,39.7,34.5,38.3,36.5,43,35.5]},"navigationToInteractiveMs":{"median":78.7,"min":55.3,"max":108.5,"raw":[108.5,78.7,55.3,57.9,75,84.8,86.6]},"mountToFirstBarsMs":[48.8,33.6,29.4,32.5,30.9,33.7,30.2],"renderedRows":20,"renderedBars":14,"longTasksAfterInteractive":[[],[],[],[],[],[],[]],"clickSelectsRow":true}
{"test":"load","lib":"dhtmlx","n":5000,"mountToInteractiveMs":{"median":74.2,"min":67.3,"max":78.5,"raw":[70.6,67.3,74.2,74.8,78.5,74.7,72]},"navigationToInteractiveMs":{"median":106.4,"min":92.6,"max":121.2,"raw":[93.4,106.4,116.3,97.3,121.2,119.5,92.6]},"mountToFirstBarsMs":[64.4,60.8,67.2,66.9,72.4,67.9,65.1],"renderedRows":20,"renderedBars":14,"longTasksAfterInteractive":[[],[],[],[],[],[],[]],"clickSelectsRow":true}
{"test":"scroll","lib":"svar","n":1000,"wheels":200,"deltaPx":100,"droppedFramesOver33ms":[7,9,5,6,5],"p95FrameMs":{"median":16.9,"min":16.8,"max":16.9},"maxFrameMs":{"median":33.5,"min":33.5,"max":33.6},"runs":[{"frames":796,"durationMs":13817.9,"medianMs":16.7,"p95Ms":16.9,"maxMs":33.5,"over33ms":7,"over50ms":0,"finalScrollTop":20000},{"frames":795,"durationMs":13801.1,"medianMs":16.7,"p95Ms":16.8,"maxMs":33.6,"over33ms":9,"over50ms":0,"finalScrollTop":20000},{"frames":796,"durationMs":13817.8,"medianMs":16.7,"p95Ms":16.9,"maxMs":33.5,"over33ms":5,"over50ms":0,"finalScrollTop":20000},{"frames":794,"durationMs":13784.6,"medianMs":16.7,"p95Ms":16.9,"maxMs":33.6,"over33ms":6,"over50ms":0,"finalScrollTop":20000},{"frames":796,"durationMs":13817.8,"medianMs":16.7,"p95Ms":16.9,"maxMs":33.5,"over33ms":5,"over50ms":0,"finalScrollTop":20000}]}
{"test":"scroll","lib":"svar","n":5000,"wheels":200,"deltaPx":100,"droppedFramesOver33ms":[8,2,8,9,9],"p95FrameMs":{"median":16.9,"min":16.8,"max":16.9},"maxFrameMs":{"median":33.5,"min":33.5,"max":33.6},"runs":[{"frames":795,"durationMs":13801.1,"medianMs":16.7,"p95Ms":16.9,"maxMs":33.5,"over33ms":8,"over50ms":0,"finalScrollTop":20000},{"frames":796,"durationMs":13817.8,"medianMs":16.7,"p95Ms":16.9,"maxMs":33.5,"over33ms":2,"over50ms":0,"finalScrollTop":20000},{"frames":794,"durationMs":13784.5,"medianMs":16.7,"p95Ms":16.8,"maxMs":33.6,"over33ms":8,"over50ms":0,"finalScrollTop":20000},{"frames":793,"durationMs":13767.9,"medianMs":16.7,"p95Ms":16.9,"maxMs":33.5,"over33ms":9,"over50ms":0,"finalScrollTop":20000},{"frames":791,"durationMs":13734.5,"medianMs":16.7,"p95Ms":16.8,"maxMs":33.5,"over33ms":9,"over50ms":0,"finalScrollTop":20000}]}
{"test":"scroll","lib":"dhtmlx","n":1000,"wheels":200,"deltaPx":100,"droppedFramesOver33ms":[0,0,0,0,0],"p95FrameMs":{"median":16.8,"min":16.8,"max":16.8},"maxFrameMs":{"median":17,"min":16.9,"max":17},"runs":[{"frames":605,"durationMs":10084.1,"medianMs":16.7,"p95Ms":16.8,"maxMs":17,"over33ms":0,"over50ms":0,"finalScrollTop":18080},{"frames":602,"durationMs":10034.2,"medianMs":16.7,"p95Ms":16.8,"maxMs":17,"over33ms":0,"over50ms":0,"finalScrollTop":18080},{"frames":607,"durationMs":10117.7,"medianMs":16.7,"p95Ms":16.8,"maxMs":17,"over33ms":0,"over50ms":0,"finalScrollTop":18080},{"frames":613,"durationMs":10217.6,"medianMs":16.7,"p95Ms":16.8,"maxMs":16.9,"over33ms":0,"over50ms":0,"finalScrollTop":18080},{"frames":609,"durationMs":10150.8,"medianMs":16.7,"p95Ms":16.8,"maxMs":16.9,"over33ms":0,"over50ms":0,"finalScrollTop":18080}]}
{"test":"scroll","lib":"dhtmlx","n":5000,"wheels":200,"deltaPx":100,"droppedFramesOver33ms":[0,0,0,0,0],"p95FrameMs":{"median":16.8,"min":16.8,"max":16.8},"maxFrameMs":{"median":17.1,"min":16.9,"max":17.1},"runs":[{"frames":609,"durationMs":10150.9,"medianMs":16.7,"p95Ms":16.8,"maxMs":16.9,"over33ms":0,"over50ms":0,"finalScrollTop":18080},{"frames":610,"durationMs":10167.5,"medianMs":16.7,"p95Ms":16.8,"maxMs":17.1,"over33ms":0,"over50ms":0,"finalScrollTop":18080},{"frames":606,"durationMs":10100.9,"medianMs":16.7,"p95Ms":16.8,"maxMs":17.1,"over33ms":0,"over50ms":0,"finalScrollTop":18080},{"frames":618,"durationMs":10300.9,"medianMs":16.7,"p95Ms":16.8,"maxMs":17.1,"over33ms":0,"over50ms":0,"finalScrollTop":18080},{"frames":615,"durationMs":10250.8,"medianMs":16.7,"p95Ms":16.8,"maxMs":17.1,"over33ms":0,"over50ms":0,"finalScrollTop":18080}]}
{"test":"heap","lib":"svar","n":1000,"retainedAfter10MB":[2.1,3,3],"growthCycles2to10MB":[0.6,0.8,0.8],"runs":[{"before":{"usedMB":2.73,"domElements":20},"mounted":{"usedMB":5.89,"domElements":475},"after1":{"usedMB":4.18,"domElements":20},"after10":{"usedMB":4.78,"domElements":20},"retainedAfter10MB":2.1,"growthCycles2to10MB":0.6},{"before":{"usedMB":1.63,"domElements":20},"mounted":{"usedMB":5.53,"domElements":475},"after1":{"usedMB":3.84,"domElements":20},"after10":{"usedMB":4.64,"domElements":20},"retainedAfter10MB":3,"growthCycles2to10MB":0.8},{"before":{"usedMB":1.63,"domElements":20},"mounted":{"usedMB":5.53,"domElements":475},"after1":{"usedMB":3.84,"domElements":20},"after10":{"usedMB":4.63,"domElements":20},"retainedAfter10MB":3,"growthCycles2to10MB":0.8}]}
{"test":"heap","lib":"dhtmlx","n":1000,"retainedAfter10MB":[2,2,2],"growthCycles2to10MB":[0.9,0.9,0.9],"runs":[{"before":{"usedMB":2.81,"domElements":19},"mounted":{"usedMB":5.06,"domElements":1317},"after1":{"usedMB":3.93,"domElements":19},"after10":{"usedMB":4.81,"domElements":19},"retainedAfter10MB":2,"growthCycles2to10MB":0.9},{"before":{"usedMB":2.81,"domElements":19},"mounted":{"usedMB":5.07,"domElements":1317},"after1":{"usedMB":3.93,"domElements":19},"after10":{"usedMB":4.81,"domElements":19},"retainedAfter10MB":2,"growthCycles2to10MB":0.9},{"before":{"usedMB":2.81,"domElements":19},"mounted":{"usedMB":5.06,"domElements":1317},"after1":{"usedMB":3.93,"domElements":19},"after10":{"usedMB":4.81,"domElements":19},"retainedAfter10MB":2,"growthCycles2to10MB":0.9}]}
{"test":"roundtrip","lib":"svar","scenario":"move, echo","mode":"echo","requested":{"kind":"move","id":3,"start":20825,"end":20829},"answer":{"end":20829,"id":3,"kind":"move","start":20825},"commandMs":39.8,"dropToAppliedMs":40.4,"samplesBetweenDropAndApply":6,"preDrag":{"left":437.8,"width":120},"final":{"left":527.8,"width":120},"snapBackSamples":{"raf":0,"afterFrame":0},"positionsBetweenDropAndApply":["527.8/120"],"firstSampleAfterApply":"527.8/120"}
{"test":"roundtrip","lib":"svar","scenario":"move, adjust","mode":"adjust","requested":{"kind":"move","id":3,"start":20827,"end":20831},"answer":{"end":20832,"id":3,"kind":"move","start":20828},"commandMs":23.2,"dropToAppliedMs":23.4,"samplesBetweenDropAndApply":2,"preDrag":{"left":527.8,"width":120},"final":{"left":617.8,"width":120},"snapBackSamples":{"raf":0,"afterFrame":0},"positionsBetweenDropAndApply":["587.8/120"],"firstSampleAfterApply":"587.8/120"}
{"test":"roundtrip","lib":"svar","scenario":"move, fail","mode":"fail","requested":{"kind":"move","id":3,"start":20831,"end":20835},"answer":"rejected by the mock core","commandMs":22.7,"dropToAppliedMs":22.8,"samplesBetweenDropAndApply":2,"preDrag":{"left":617.8,"width":120},"final":{"left":617.8,"width":120},"snapBackSamples":{"raf":0,"afterFrame":0},"positionsBetweenDropAndApply":["707.8/120"],"firstSampleAfterApply":"617.8/120"}
{"test":"roundtrip","lib":"svar","scenario":"resize end, echo","mode":"echo","requested":{"kind":"resize-end","id":6,"start":20835,"end":20841},"answer":{"end":20841,"id":6,"kind":"resize-end","start":20835},"commandMs":23.3,"dropToAppliedMs":23.5,"samplesBetweenDropAndApply":4,"preDrag":{"left":827.8,"width":120},"final":{"left":827.8,"width":180},"snapBackSamples":{"raf":0,"afterFrame":0},"positionsBetweenDropAndApply":["827.8/180"],"firstSampleAfterApply":"827.8/180"}
{"test":"roundtrip","lib":"svar","scenario":"resize end, adjust","mode":"adjust","requested":{"kind":"resize-end","id":6,"start":20835,"end":20842},"answer":{"end":20843,"id":6,"kind":"resize-end","start":20836},"commandMs":23.4,"dropToAppliedMs":23.5,"samplesBetweenDropAndApply":2,"preDrag":{"left":827.8,"width":180},"final":{"left":857.8,"width":210},"snapBackSamples":{"raf":0,"afterFrame":0},"positionsBetweenDropAndApply":["827.8/210"],"firstSampleAfterApply":"827.8/210"}
{"test":"roundtrip","lib":"svar","scenario":"resize end, fail","mode":"fail","requested":{"kind":"resize-end","id":6,"start":20836,"end":20845},"answer":"rejected by the mock core","commandMs":23.5,"dropToAppliedMs":23.6,"samplesBetweenDropAndApply":2,"preDrag":{"left":857.8,"width":210},"final":{"left":857.8,"width":210},"snapBackSamples":{"raf":0,"afterFrame":0},"positionsBetweenDropAndApply":["857.8/270"],"firstSampleAfterApply":"857.8/210"}
{"test":"roundtrip","lib":"svar","scenario":"link, echo","mode":"echo","requested":{"kind":"link","id":1796835132105,"source":4,"target":7,"type":"e2s"},"answer":{"id":1796835132105,"kind":"link","source":4,"target":7,"type":"e2s"},"commandMs":24.8,"dropToAppliedMs":25.5,"samplesBetweenDropAndApply":4,"requestedType":"e2s","linkElements":{"before":8,"after":9},"framesWithoutLinkBetweenDropAndApply":4,"firstSampleAfterApplyShowsLink":true}
{"test":"roundtrip","lib":"svar","scenario":"link, fail","mode":"fail","requested":{"kind":"link","id":1796835133105,"source":5,"target":8,"type":"e2s"},"answer":"rejected by the mock core","commandMs":22.8,"dropToAppliedMs":23.1,"samplesBetweenDropAndApply":2,"requestedType":"e2s","linkElements":{"before":9,"after":9},"framesWithoutLinkBetweenDropAndApply":2,"firstSampleAfterApplyShowsLink":true}
{"test":"roundtrip","lib":"svar","scenario":"issue #36 check, fast release","dragsRegistered":"0/10","barMatchesDates":"10/10"}
{"test":"roundtrip","lib":"svar","scenario":"issue #36 check, slow release","dragsRegistered":"10/10","barMatchesDates":"10/10"}
{"test":"roundtrip","lib":"dhtmlx","scenario":"move, echo","mode":"echo","requested":{"kind":"move","id":3,"start":20825,"end":20829},"answer":{"end":20829,"id":3,"kind":"move","start":20825},"commandMs":36.5,"dropToAppliedMs":40.2,"samplesBetweenDropAndApply":4,"preDrag":{"left":433.8,"width":120},"final":{"left":523.8,"width":119},"snapBackSamples":{"raf":0,"afterFrame":0},"positionsBetweenDropAndApply":["523.8/119"],"firstSampleAfterApply":"523.8/119"}
{"test":"roundtrip","lib":"dhtmlx","scenario":"move, adjust","mode":"adjust","requested":{"kind":"move","id":3,"start":20827,"end":20831},"answer":{"end":20832,"id":3,"kind":"move","start":20828},"commandMs":23.1,"dropToAppliedMs":26.6,"samplesBetweenDropAndApply":2,"preDrag":{"left":523.8,"width":119},"final":{"left":612.8,"width":120},"snapBackSamples":{"raf":0,"afterFrame":0},"positionsBetweenDropAndApply":["582.8/120"],"firstSampleAfterApply":"612.8/120"}
{"test":"roundtrip","lib":"dhtmlx","scenario":"move, fail","mode":"fail","requested":{"kind":"move","id":3,"start":20831,"end":20835},"answer":"rejected by the mock core","commandMs":22.9,"dropToAppliedMs":26,"samplesBetweenDropAndApply":4,"preDrag":{"left":612.8,"width":120},"final":{"left":612.8,"width":120},"snapBackSamples":{"raf":0,"afterFrame":0},"positionsBetweenDropAndApply":["702.8/120"],"firstSampleAfterApply":"612.8/120"}
{"test":"roundtrip","lib":"dhtmlx","scenario":"resize end, echo","mode":"echo","requested":{"kind":"resize-end","id":6,"start":20835,"end":20841},"answer":{"end":20841,"id":6,"kind":"resize-end","start":20835},"commandMs":23.2,"dropToAppliedMs":27.7,"samplesBetweenDropAndApply":4,"preDrag":{"left":822.8,"width":120},"final":{"left":822.8,"width":180},"snapBackSamples":{"raf":0,"afterFrame":0},"positionsBetweenDropAndApply":["822.8/180"],"firstSampleAfterApply":"822.8/180"}
{"test":"roundtrip","lib":"dhtmlx","scenario":"resize end, adjust","mode":"adjust","requested":{"kind":"resize-end","id":6,"start":20835,"end":20842},"answer":{"end":20843,"id":6,"kind":"resize-end","start":20836},"commandMs":22.6,"dropToAppliedMs":29.4,"samplesBetweenDropAndApply":4,"preDrag":{"left":822.8,"width":180},"final":{"left":852.8,"width":210},"snapBackSamples":{"raf":0,"afterFrame":0},"positionsBetweenDropAndApply":["822.8/210"],"firstSampleAfterApply":"852.8/210"}
{"test":"roundtrip","lib":"dhtmlx","scenario":"resize end, fail","mode":"fail","requested":{"kind":"resize-end","id":6,"start":20836,"end":20845},"answer":"rejected by the mock core","commandMs":24.5,"dropToAppliedMs":28.6,"samplesBetweenDropAndApply":4,"preDrag":{"left":852.8,"width":210},"final":{"left":852.8,"width":210},"snapBackSamples":{"raf":0,"afterFrame":0},"positionsBetweenDropAndApply":["852.8/270"],"firstSampleAfterApply":"852.8/210"}
{"test":"roundtrip","lib":"dhtmlx","scenario":"link, echo","mode":"echo","requested":{"kind":"link","id":1796835150372,"source":4,"target":7,"type":"e2s"},"answer":{"id":1796835150372,"kind":"link","source":4,"target":7,"type":"e2s"},"commandMs":22.7,"dropToAppliedMs":24.6,"samplesBetweenDropAndApply":2,"requestedType":"e2s","linkElements":{"before":10,"after":11},"framesWithoutLinkBetweenDropAndApply":2,"firstSampleAfterApplyShowsLink":true}
{"test":"roundtrip","lib":"dhtmlx","scenario":"link, fail","mode":"fail","requested":{"kind":"link","id":1796835151531,"source":5,"target":8,"type":"e2s"},"answer":"rejected by the mock core","commandMs":23.6,"dropToAppliedMs":23.8,"samplesBetweenDropAndApply":4,"requestedType":"e2s","linkElements":{"before":11,"after":11},"framesWithoutLinkBetweenDropAndApply":4,"firstSampleAfterApplyShowsLink":true}
{"test":"roundtrip","lib":"dhtmlx","scenario":"move, echo, without pending preview","mode":"echo","requested":{"kind":"move","id":7,"start":20843,"end":20846},"answer":{"end":20846,"id":7,"kind":"move","start":20843},"commandMs":22.6,"dropToAppliedMs":29.2,"samplesBetweenDropAndApply":4,"preDrag":{"left":972.8,"width":90},"final":{"left":1062.8,"width":90},"snapBackSamples":{"raf":2,"afterFrame":2},"positionsBetweenDropAndApply":["972.8/90"],"firstSampleAfterApply":"1062.8/90"}
{"test":"roundtrip","lib":"dhtmlx","scenario":"issue #36 check, fast release","dragsRegistered":"10/10","barMatchesDates":"10/10"}
{"test":"roundtrip","lib":"dhtmlx","scenario":"issue #36 check, slow release","dragsRegistered":"10/10","barMatchesDates":"10/10"}
{"test":"external","lib":"svar","how":"stream","changes":100,"applied":100,"selectedBarMovedPx":30,"before":{"scrollTop":3600,"selected":[105],"closed":[113,446,779],"checkedGroupsOpen":[false,false,false]},"after":{"scrollTop":3600,"selected":[105],"closed":[113,446,779],"checkedGroupsOpen":[false,false,false]},"scrollKept":true,"selectionKept":true,"expandedStateKept":true}
{"test":"external","lib":"svar","how":"batch","changes":100,"applied":100,"selectedBarMovedPx":30,"before":{"scrollTop":3600,"selected":[105],"closed":[113,446,779],"checkedGroupsOpen":[false,false,false]},"after":{"scrollTop":3600,"selected":[105],"closed":[113,446,779],"checkedGroupsOpen":[false,false,false]},"scrollKept":true,"selectionKept":true,"expandedStateKept":true}
{"test":"external","lib":"dhtmlx","how":"stream","changes":100,"applied":100,"selectedBarMovedPx":30,"before":{"scrollTop":3600,"selected":[105],"closed":[113,446,779],"checkedGroupsOpen":[false,false,false]},"after":{"scrollTop":3600,"selected":[105],"closed":[113,446,779],"checkedGroupsOpen":[false,false,false]},"scrollKept":true,"selectionKept":true,"expandedStateKept":true}
{"test":"external","lib":"dhtmlx","how":"batch","changes":100,"applied":100,"selectedBarMovedPx":30,"before":{"scrollTop":3600,"selected":[105],"closed":[113,446,779],"checkedGroupsOpen":[false,false,false]},"after":{"scrollTop":3600,"selected":[105],"closed":[113,446,779],"checkedGroupsOpen":[false,false,false]},"scrollKept":true,"selectionKept":true,"expandedStateKept":true}
{"test":"theme","lib":"svar","light":{"htmlDark":false,"chartBackground":"rgb(255, 255, 255)","barBackground":"lab(15.204 0 0)","barText":"lab(98.26 0 0)","rowText":"lab(15.204 0 0)","mountCount":1,"sameChart":true},"dark":{"htmlDark":true,"chartBackground":"color(srgb 0.0874075 0.0874239 0.087419)","barBackground":"lab(96.52 -0.0000596046 0)","barText":"lab(15.204 0 0)","rowText":"lab(96.52 -0.0000596046 0)","mountCount":1,"sameChart":true},"remounted":false,"screenshots":["svar-light.png","svar-dark.png"]}
{"test":"theme","lib":"dhtmlx","light":{"htmlDark":false,"chartBackground":"rgb(255, 255, 255)","barBackground":"lab(15.204 0 0)","barText":"lab(98.26 0 0)","rowText":"lab(15.204 0 0)","mountCount":1,"sameChart":true},"dark":{"htmlDark":true,"chartBackground":"color(srgb 0.0874075 0.0874239 0.087419)","barBackground":"lab(96.52 -0.0000596046 0)","barText":"lab(15.204 0 0)","rowText":"lab(96.52 -0.0000596046 0)","mountCount":1,"sameChart":true},"remounted":false,"screenshots":["dhtmlx-light.png","dhtmlx-dark.png"]}
{"test":"roundtrip","lib":"svar","scenario":"link start-to-start drawn in the UI","mode":"echo","requested":{"kind":"link","id":1796835171761,"source":4,"target":7,"type":"s2s"},"answer":{"id":1796835171761,"kind":"link","source":4,"target":7,"type":"s2s"},"commandMs":25,"dropToAppliedMs":25.4,"samplesBetweenDropAndApply":4,"requestedType":"s2s","linkElements":{"before":8,"after":9},"framesWithoutLinkBetweenDropAndApply":4,"firstSampleAfterApplyShowsLink":true}
{"test":"roundtrip","lib":"svar","scenario":"link finish-to-finish drawn in the UI","mode":"echo","requested":{"kind":"link","id":1796835172775,"source":5,"target":8,"type":"e2e"},"answer":{"id":1796835172775,"kind":"link","source":5,"target":8,"type":"e2e"},"commandMs":23.8,"dropToAppliedMs":24.2,"samplesBetweenDropAndApply":2,"requestedType":"e2e","linkElements":{"before":9,"after":10},"framesWithoutLinkBetweenDropAndApply":2,"firstSampleAfterApplyShowsLink":false}
{"test":"gaps","lib":"svar","check":"s2s, e2e, s2e links applied from the core","typesHeld":["s2s","e2e","s2e"],"linkElements":{"before":10,"after":13}}
{"test":"gaps","lib":"svar","check":"grid row reorder by drag (vetoed by the adapter)","reportedMoves":[{"id":5,"target":7,"mode":"after"}],"rowOrderBefore":[1,2,3,4,5,6,7,8,9,10,11,12],"rowOrderAfter":[1,2,3,4,6,7,5,8,9,10,11,12]}
{"test":"roundtrip","lib":"dhtmlx","scenario":"link start-to-start drawn in the UI","mode":"echo","requested":{"kind":"link","id":1796835176099,"source":4,"target":7,"type":"s2s"},"answer":{"id":1796835176099,"kind":"link","source":4,"target":7,"type":"s2s"},"commandMs":28.2,"dropToAppliedMs":30.1,"samplesBetweenDropAndApply":4,"requestedType":"s2s","linkElements":{"before":10,"after":11},"framesWithoutLinkBetweenDropAndApply":4,"firstSampleAfterApplyShowsLink":true}
{"test":"roundtrip","lib":"dhtmlx","scenario":"link finish-to-finish drawn in the UI","mode":"echo","requested":{"kind":"link","id":1796835177247,"source":5,"target":8,"type":"e2e"},"answer":{"id":1796835177247,"kind":"link","source":5,"target":8,"type":"e2e"},"commandMs":23.6,"dropToAppliedMs":25.2,"samplesBetweenDropAndApply":4,"requestedType":"e2e","linkElements":{"before":11,"after":12},"framesWithoutLinkBetweenDropAndApply":4,"firstSampleAfterApplyShowsLink":true}
{"test":"gaps","lib":"dhtmlx","check":"s2s, e2e, s2e links applied from the core","typesHeld":["s2s","e2e","s2e"],"linkElements":{"before":12,"after":15}}
{"test":"gaps","lib":"dhtmlx","check":"grid row reorder by drag (vetoed by the adapter)","reportedMoves":[{"id":5,"parent":2,"index":2}],"rowOrderBefore":[1,2,3,4,5,6,7,8,9,10,11,12],"rowOrderAfter":[1,2,3,4,5,6,7,8,9,10,11,12]}
{"test":"network","lib":"svar","resourceOrigins":["http://localhost:1547"],"linkElements":["http://localhost:1547/assets/jsx-runtime-CW8-t25h.js","http://localhost:1547/assets/react-dom-eJK-5PD2.js","http://localhost:1547/assets/index-DslK7wvZ.css","http://localhost:1547/assets/svar-B2JC1ufj.js","http://localhost:1547/assets/date-fns-fOdhKZy4.js","http://localhost:1547/assets/svar-CEzg91x1.css"]}
{"test":"network","lib":"dhtmlx","resourceOrigins":["http://localhost:1547"],"linkElements":["http://localhost:1547/assets/jsx-runtime-CW8-t25h.js","http://localhost:1547/assets/react-dom-eJK-5PD2.js","http://localhost:1547/assets/index-DslK7wvZ.css","http://localhost:1547/assets/dhtmlx-CZTMEQ6f.js","http://localhost:1547/assets/dhtmlx-UC6eKU5O.css"]}
```

### Load and scroll

| | SVAR 1,000 | SVAR 5,000 | DHTMLX 1,000 | DHTMLX 5,000 |
|---|---|---|---|---|
| Mount to interactive, median (min to max), 7 runs | 154 ms (144 to 183) | 693 ms (666 to 699) | 38 ms (35 to 55) | 74 ms (67 to 78) |
| Navigation to interactive | 188 ms (178 to 216) | 719 ms (695 to 724) | 79 ms (55 to 109) | 106 ms (93 to 121) |
| Mount to first bars | 30 to 37 ms | 101 to 118 ms | 29 to 49 ms | 61 to 72 ms |
| Scroll: frames over 33 ms, 5 runs | 7, 9, 5, 6, 5 of ~795 | 8, 2, 8, 9, 9 | 0, 0, 0, 0, 0 of ~607 | 0, 0, 0, 0, 0 |
| Scroll: p95 / max frame | 16.9 / 33.6 ms | 16.9 / 33.6 ms | 16.8 / 17.0 ms | 16.8 / 17.1 ms |

SVAR draws its first bars about 30 ms after mount at 1,000 tasks but stays busy for another
~120 ms; its time grows with the task count (×4.5 from 1,000 to 5,000), DHTMLX's much less (×1.9).
Development runs of the same script earlier on the same day gave higher SVAR figures (medians
225 ms at 1,000 and 1,104 ms at 5,000 tasks; DHTMLX 64 and 114 ms), which shows the host noise; the
1,000-task limit holds in all of them. Every dropped SVAR frame is exactly one missed vsync
(33.5 to 33.6 ms); whether such isolated frames are visible was not judged by a person. In an
earlier development run one DHTMLX 5,000-task scroll run had two frames over 33 ms, the longest
200 ms; the recorded run has none.

### Command round trip

| Scenario | SVAR: samples between release and apply / snap-back samples | DHTMLX: same |
|---|---|---|
| Move 3 days, echo | 6 / 0 (bar at the drop position, then the answer: same) | 4 / 0 |
| Move 2 days, core answers 3 | 2 / 0 (drop position 587.8, final 617.8) | 2 / 0 (582.8, final 612.8) |
| Move 3 days, core fails | 2 / 0 (drop position until the error, then pre-drag position) | 4 / 0 |
| Resize end +2 days, echo | 4 / 0 | 4 / 0 |
| Resize end +1 day, core answers a shifted task | 2 / 0 | 4 / 0 |
| Resize end +2 days, core fails | 2 / 0 (back to the old width after the error) | 4 / 0 |
| Link 4→7, echo | link shown from the first sample after apply | same |
| Link 5→8, core fails | no link before or after | same |
| Move without the pending preview (DHTMLX only) | | 4 / **4** (2 rAF and 2 after-frame samples at the pre-drag box) |

Release to applied answer took 22.8 to 40.4 ms (the mock sleeps 20 ms). How each library behaves
between the veto and the answer:

- **SVAR:** returning `false` from the `update-task` intercept leaves the bar where `drag-task` put
  it (the store's `$x`/`$w`), with the old dates still in the store, so the drop position stays on
  screen without any adapter code. Writing the answer with `eventSource: "remote"` updates the dates
  and recomputes the bar; for a failure, writing the old dates back moves the bar back.
- **DHTMLX:** returning `false` from `onBeforeTaskChanged` makes DHTMLX restore the task and
  re-render it inside the same mouse-up task. Without help the old position is painted for two
  frames (the last row of the table). The adapter therefore puts the dropped dates back on the task object in a
  microtask, before the frame is painted, and calls `refreshTask`; the core's answer then goes in
  with `updateTask`. For those ~25 ms DHTMLX's in-memory task holds the dropped dates; nothing reads
  them as data.
- **Links:** neither library shows a vetoed link until the answer arrives (2 to 4 samples without
  the new link after the release). SVAR renders asynchronously after `add-link`; in the gaps run its
  e2e link appeared one sample after the apply call.

### Edit paths outside the veto hooks (DHTMLX)

The round trips above cover the edits the adapters veto. In its default configuration DHTMLX also
changes its own data through other paths. `edit-paths.mjs` drives four of them with real mouse
input, each on a fresh 1,000-task DHTMLX page, and records the library's link or task count, the
grid row text or the progress bar width, and `spike.rounds.length` (commands the adapter sent).
Output of `node spikes/gantt/edit-paths.mjs 9547` (exit 0), as printed:

```text
{"test":"edit-paths","path":"double-click a link, OK in DHTMLX's confirm","linkId":"1000000","dialogText":"Link Task 1.1.1 – Task 1.1.2 will be deleted OK Cancel","before":{"links":970,"commands":0},"after":{"links":969,"commands":0},"linkElementStillRendered":false}
{"test":"edit-paths","path":"double-click a bar, Delete and OK in DHTMLX's lightbox","taskId":5,"lightboxOpened":true,"dialogText":"Task will be deleted permanently, are you sure? OK Cancel","before":{"tasks":1000,"commands":0},"after":{"tasks":999,"commands":0},"rowStillRendered":false}
{"test":"edit-paths","path":"double-click a bar, type in DHTMLX's lightbox, Save","taskId":6,"before":{"row":"Task 1.1.4 2027-01-17 4","commands":0},"after":{"row":"Task 1.1.4 edited 2027-01-17 4","commands":0}}
{"test":"edit-paths","path":"drag the progress knob","taskId":7,"before":{"progressWidth":"0px","commands":0},"after":{"progressWidth":"44px","commands":0}}
```

All four changed the chart's data and sent no command. How each path works, and how it is turned
off or vetoed, was read from the installed `dhtmlx-gantt` 10.1.1 (`codebase/dhtmlxgantt.es.js`,
`es.js` below, and `codebase/dhtmlxgantt.d.ts`; line numbers of those files):

| Path | What the source does | Off by configuration | Cancelable event |
|---|---|---|---|
| Link double-click | A double-click on a link calls `onLinkDblClick`; unless that returns `false` or the link is read-only, DHTMLX's confirm opens and OK calls `deleteLink` (es.js 31868) | no option (only `readonly`) | `onLinkDblClick`, before the confirm; `onBeforeLinkDelete`, fired by `deleteLink` after it (es.js 10528, 10667, 12123) |
| Lightbox | A task double-click calls `showLightbox` when `details_on_dblclick` is set (default `true`, es.js 9029, 26448), which stops if `onBeforeLightbox` returns `false` (es.js 34367). Save mixes the form values into the task object, then calls `refreshTask` and `updateTask` (es.js 34523); Delete opens the confirm and calls `deleteTask` (es.js 34474, 14934) | `details_on_dblclick: false` | `onBeforeLightbox`; `onBeforeTaskDelete`. `onBeforeTaskUpdate` fires only after Save has changed the task object |
| Progress drag | `drag_progress` defaults to `true` (es.js 8974); the drop fires `onBeforeTaskChanged` with mode `"progress"`, and `false` puts the original task back (es.js 31328, 31551) | `drag_progress: false` | `onBeforeTaskChanged`, mode `"progress"` |
| Inline editors (not configured in the spike) | Starting an edit fires `onBeforeEditStart`, saving fires `onBeforeSave` (es.js 29640, 29735; `InlineEditorEvents`, d.ts 7825) | no `editor` on a column | `onBeforeEditStart`, `onBeforeSave` |
| Keyboard navigation (not enabled in the spike) | Delete runs the lightbox's delete with its confirm, Enter opens the lightbox (es.js 2288 to 2293); plugins are active only after `gantt.plugins({ … : true })` (es.js 26109) | plugin not enabled | the events above; `removeShortcut` (d.ts 3843) |

These are the paths the spike found, not a complete list. The 10.1.1 bundle names 49 distinct
`onBefore…` events (`grep -o '"onBefore[A-Za-z]*"' codebase/dhtmlxgantt.es.js | sort -u`); M4
checks each one that can change task or link data, and every edit DHTMLX enables by default, when
it builds the view. SVAR has paths of the same kind that its adapter lets through (the progress drag
and its task editor); they were not enumerated, as SVAR is not chosen.

### External changes, theme, gaps, heap, network

- **100 external changes:** both libraries kept scroll offset 3,600, selection `[105]` and the three
  collapsed groups `[113, 446, 779]`, applied all 100 changes and moved the selected bar by 30 px,
  for changes one per task and for all 100 in one task.
- **Dark mode:** in both, toggling `.dark` changed the chart background, bar and text colours, with
  the same chart object and root element and no remount. SVAR exceptions, both from its source
  (`@svar-ui/react-gantt` 2.8.5 `dist/index.es.js`):
  - The chart's cell grid is painted on a canvas with a colour read once, in a mount effect, from
    `--wx-gantt-border`, taking the text after the first `#` (`Is()`, around line 724). A token such
    as `color-mix(in oklab, #000 8%, transparent)` turns into an invalid colour and black lines, and
    a theme switch cannot change it. The spike sets a neutral `#80808033` for that one variable,
    scoped to the chart area.
  - `Willow` loads `https://cdn.svar.dev/fonts/wxi/wx-icons.css` (and its fonts) unless
    `fonts={false}`; the packages do not ship that icon font. With `fonts={false}` the grid's
    expand/collapse icons are empty (see the SVAR screenshots: no arrows before "Project 1").

  | | Light | Dark |
  |---|---|---|
  | SVAR | ![SVAR light](gantt-library/svar-light.png) | ![SVAR dark](gantt-library/svar-dark.png) |
  | DHTMLX | ![DHTMLX light](gantt-library/dhtmlx-light.png) | ![DHTMLX dark](gantt-library/dhtmlx-dark.png) |

  The DHTMLX screenshots show the link handles of Task 1.1.3, where the mouse was left by the
  previous test.
- **Link types:** both hold and draw s2s, e2e and s2e links written from the core (3 more link
  elements each), and both let the user create s2s and e2e links (request types `s2s`, `e2e`) as
  well as e2s. The free editions do not limit link types.
- **Grid row reorder:** both offer it. SVAR moves the row in its store on every in-progress
  `move-task`, so after the drop is vetoed the order is `[1,2,3,4,6,7,5,8,…]`; the adapter would
  have to move the row back itself or veto every step. DHTMLX reported `{ id: 5, parent: 2,
  index: 2 }` to `onBeforeRowDragEnd` and, after `false`, kept `[1,2,3,4,5,6,7,8,…]`.
- **Heap after 10 mount/unmount cycles** (1,000 tasks): SVAR +2.1, +3.0, +3.0 MB over the
  pre-mount heap (+0.6 to 0.8 MB over cycles 2 to 10), DHTMLX +2.0 MB in all three runs (+0.9 MB over
  cycles 2 to 10). The DOM returns to its pre-mount element count in both. The harness is the same
  for both, so the figures compare the libraries; they do not separate library retention from the
  harness's own.
- **Network:** with the settings above, every resource of either page came from
  `http://localhost:1547`.

### Bundle and dependencies

| Added to the build | SVAR 2.8.5 | DHTMLX 10.1.1 |
|---|---|---|
| JS, raw / gzip | 276,325 / 87,087 B (of it `date-fns` 22,279 / 6,300 B) | 1,113,835 / 271,551 B |
| CSS, raw / gzip | 161,773 / 22,341 B (`all.css`, as the readme prescribes) | 205,518 / 64,035 B |
| Base of the spike for scale (React, harness, tokens) | JS 72,166 B gzip, CSS 4,149 B gzip | same |

**Duplicate `date-fns`:** SVAR pins `date-fns` 3.6.0 exactly. Keel's app lockfile resolves
`date-fns` 4.4.0 as an optional peer of `@base-ui/react` 1.9.0, but no file in `apps/desktop/src`
or in `@base-ui/react` imports `date-fns` today (grep), so today 3.6.0 would be the only copy. If
Keel ever bundles `date-fns` 4, SVAR's pin adds a second copy of about 6.3 KB gzipped.

Runtime packages each candidate adds to the shipped app (`pnpm list --prod --depth Infinity` and
each package's own `package.json` and license file):

- **DHTMLX:** `dhtmlx-gantt` 10.1.1 only, MIT, `LICENSE.md` "The MIT License (MIT) Copyright (c)
  2026 XB Software". No dependencies. The package also ships `AGENTS.md` and `CLAUDE.md` files for
  coding assistants; they play no part at runtime.
- **SVAR:** `@svar-ui/react-gantt` 2.8.5 plus `comments-locales` 2.6.3, `core-locales` 2.6.3,
  `editor-locales` 2.7.2, `filter-locales` 2.6.3, `filter-store` 2.6.3, `gantt-data-provider`
  2.8.4, `gantt-locales` 2.8.4, `gantt-store` 2.8.4, `grid-data-provider` 2.7.7, `grid-locales`
  2.7.7, `grid-store` 2.7.7, `lib-data-provider` 1.7.4, `lib-dom` 0.12.2 and 0.14.2, `lib-react`
  1.3.1, `lib-state` 1.10.1, `react-comments` 2.6.4, `react-core` 2.6.4, `react-editor` 2.7.4,
  `react-filter` 2.6.4, `react-grid` 2.7.9, `react-menu` 2.6.4, `react-tasklist` 2.6.4,
  `react-toolbar` 2.6.4, `tasklist-locales` 2.6.3 (all `@svar-ui/`, all `"license": "MIT"`), and
  `date-fns` 3.6.0 (MIT). `react-gantt`'s `license.txt` is "MIT License, Copyright (c) 2025 XB
  Software Sp. z o.o"; 11 of the 26 SVAR installs (`comments-locales`, `core-locales`,
  `filter-locales`, `grid-data-provider`, `grid-locales`, `lib-data-provider`, both `lib-dom`,
  `lib-react`, `lib-state`, `tasklist-locales`) ship no license file.

Spike-only packages (not candidates): `react` and `react-dom` 19.3.1, `scheduler` 0.28.0 (MIT),
`@tauri-apps/api` 2.13.0 (Apache-2.0 OR MIT), `@fontsource-variable/inter` 5.3.1 (OFL-1.1, as in the
app); dev: `vite` 8.4.2, `@vitejs/plugin-react` 6.3.1, `typescript` 6.0.3, `tailwindcss` and
`@tailwindcss/vite` 4.3.5, `@types/react` 19.3.3, `@types/react-dom` 19.3.0, `@types/node` 26.6.11.
Shell crate: `tauri` 2.13.0, `tauri-build` 2.8.0, `serde_json` 1.0.157, resolved from a copy of the
workspace `Cargo.lock`. No GPL or AGPL package in either candidate's tree.

## Consequences for M4

- Mount DHTMLX imperatively in a React component (`Gantt.getGanttInstance()` per mount,
  `destructor()` on unmount); the official React wrapper is a paid product.
- Veto bar moves and resizes in `onBeforeTaskChanged`, link creation in `onBeforeLinkAdd` and row
  reorders in `onBeforeRowDragEnd`, send each as a core command, and write the answer with
  `updateTask` / `addLink`; keep the microtask preview after a vetoed drag, or the old position is
  painted for about two frames.
- Close the edit paths those hooks miss (see "Edit paths outside the veto hooks"): set
  `details_on_dblclick` to `false` and cancel `onBeforeLightbox` (vetoing the lightbox's Save in
  `onBeforeTaskUpdate` comes too late, the task object is already changed); cancel
  `onLinkDblClick`; set `drag_progress` to `false` or veto mode `"progress"` in
  `onBeforeTaskChanged`; veto `onBeforeTaskDelete`, `onBeforeLinkDelete`, `onBeforeTaskAdd` and
  `onBeforeLinkAdd` for every change the view is not writing from a core answer; turn on inline
  editors only with `onBeforeEditStart` / `onBeforeSave` vetoed, and keyboard navigation only with
  its Delete and Enter shortcuts replaced. Check every other cancelable `onBefore…` event and
  default edit of the shipped version; the list above is what the spike found.
- Use no DHTMLX lightbox, confirm or message UI: dialogs and editors come from coss ui (ADR-0009)
  and send core commands.
- Keep `--dhx-gantt-font-family` mapped to Keel's font: DHTMLX's own `Inter` face points at
  `fonts.gstatic.com`.
- Load the Gantt view as its own chunk: DHTMLX is 336 KB gzipped.

## Checks

- `pnpm --dir spikes/gantt run build` (TypeScript `--noEmit` and `vite build`): pass.
- `cargo fmt --manifest-path spikes/gantt/src-tauri/Cargo.toml --check` and
  `cargo clippy --manifest-path spikes/gantt/src-tauri/Cargo.toml --all-targets -- -D warnings`:
  pass.
- `shellcheck spikes/gantt/run.sh`: pass.
- `node spikes/gantt/edit-paths.mjs 9547` against the running shell: exit 0 (output above).
- `pnpm --dir spikes/gantt install --frozen-lockfile` from an empty `node_modules`: pass.
