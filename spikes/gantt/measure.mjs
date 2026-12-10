// Measures both Gantt libraries in the running spike shell (WebView2) over the Chrome DevTools
// Protocol, with real mouse and wheel input, and prints every result. `run.sh` builds the spike,
// starts `vite preview` and the shell, and calls this; to run it by hand:
//
//   node spikes/gantt/measure.mjs <devtools-port> [bundle|load|scroll|heap|roundtrip|external|theme|gaps|network ...]
//
// Every test asserts its own preconditions (task and link counts, the scroll offset reached, that
// the library registered a drag) and throws when one does not hold.
import { readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { gzipSync } from "node:zlib";

const here = path.dirname(fileURLToPath(import.meta.url));
const shotDir = path.join(here, "..", "..", "docs", "spikes", "gantt-library");
const BASE = "http://localhost:1547/";
const LIBS = ["svar", "dhtmlx"];
const CELL = 30;
const ROW = 36;

const [port = "9547", ...requested] = process.argv.slice(2);
const ALL = ["bundle", "load", "scroll", "heap", "roundtrip", "external", "theme", "gaps", "network"];
const tests = requested.length ? requested : ALL;

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const round1 = (v) => Math.round(v * 10) / 10;
const median = (xs) => {
  const s = [...xs].sort((a, b) => a - b);
  return s.length % 2 ? s[(s.length - 1) / 2] : (s[s.length / 2 - 1] + s[s.length / 2]) / 2;
};
const quantile = (xs, q) => [...xs].sort((a, b) => a - b)[Math.min(xs.length - 1, Math.floor(q * xs.length))];
const spread = (xs) => ({ median: round1(median(xs)), min: round1(Math.min(...xs)), max: round1(Math.max(...xs)) });
function check(condition, message) {
  if (!condition) throw new Error(`precondition failed: ${message}`);
}
const out = (record) => console.log(JSON.stringify(record));

// ---------------------------------------------------------------------------------------------
// DevTools connection

let cdp = null;
async function connect() {
  if (cdp) return cdp;
  const targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
  const page = targets.find((t) => t.type === "page" && t.url.startsWith(BASE));
  if (!page) throw new Error(`no spike page on port ${port}: ${JSON.stringify(targets)}`);
  const ws = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => {
    ws.addEventListener("open", resolve, { once: true });
    ws.addEventListener("error", reject, { once: true });
  });
  let nextId = 0;
  const pending = new Map();
  const exceptions = [];
  ws.addEventListener("message", (event) => {
    const message = JSON.parse(event.data);
    if (message.method === "Runtime.exceptionThrown") {
      const d = message.params.exceptionDetails;
      exceptions.push(d.exception?.description ?? d.text);
    }
    const handler = pending.get(message.id);
    if (!handler) return;
    pending.delete(message.id);
    if (message.error) handler.reject(new Error(JSON.stringify(message.error)));
    else handler.resolve(message.result);
  });
  const send = (method, params = {}) => {
    const id = ++nextId;
    ws.send(JSON.stringify({ id, method, params }));
    return new Promise((resolve, reject) => pending.set(id, { resolve, reject }));
  };
  await send("Runtime.enable");
  await send("Page.enable");
  cdp = { ws, send, exceptions };
  return cdp;
}

async function evaluate(expression) {
  const { send } = await connect();
  const { result, exceptionDetails } = await send("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
  if (exceptionDetails) throw new Error(`${expression.slice(0, 200)}: ${exceptionDetails.exception?.description ?? exceptionDetails.text}`);
  return result.value;
}

let runCounter = 0;
// Loads a fresh page for `lib` with `n` tasks and waits until it reports the chart interactive
// (or, with mount=manual, until the harness is up).
async function open(lib, n, extra = "") {
  const { send, exceptions } = await connect();
  exceptions.length = 0;
  const url = `${BASE}?lib=${lib}&n=${n}&run=${++runCounter}${extra}`;
  await send("Page.navigate", { url });
  const manual = extra.includes("mount=manual");
  const deadline = Date.now() + 60_000;
  for (;;) {
    if (exceptions.length) throw new Error(`page exception: ${exceptions.join("\n")}`);
    const state = await evaluate(`location.href === ${JSON.stringify(url)} && window.spike ? (${manual} || window.spike.load !== null) : false`).catch(() => false);
    if (state) break;
    if (Date.now() > deadline) throw new Error(`page ${url} not ready within 60 s`);
    await sleep(100);
  }
  return manual ? null : evaluate("spike.load");
}

function assertNoExceptions() {
  if (cdp?.exceptions.length) throw new Error(`page exception: ${cdp.exceptions.join("\n")}`);
}

async function mouse(type, x, y, extra = {}) {
  const { send } = await connect();
  await send("Input.dispatchMouseEvent", { type, x, y, button: type === "mouseMoved" && !extra.buttons ? "none" : "left", clickCount: 1, ...extra });
}

// A real drag: press, move in `steps` steps 16 ms apart, release.
async function drag(from, to, steps = 10) {
  await mouse("mouseMoved", from.x, from.y);
  await sleep(50);
  await mouse("mousePressed", from.x, from.y);
  for (let i = 1; i <= steps; i++) {
    await mouse("mouseMoved", from.x + ((to.x - from.x) * i) / steps, from.y + ((to.y - from.y) * i) / steps, { buttons: 1 });
    await sleep(16);
  }
  await mouse("mouseReleased", to.x, to.y);
}

async function click(at) {
  await mouse("mouseMoved", at.x, at.y);
  await sleep(30);
  await mouse("mousePressed", at.x, at.y);
  await mouse("mouseReleased", at.x, at.y);
}

const box = (expr) =>
  evaluate(`(() => { const el = ${expr}; if (!el) return null; const r = el.getBoundingClientRect(); return { left: r.left, top: r.top, width: r.width, height: r.height, x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);

const SELECTORS = {
  svar: {
    timeline: ".wx-chart",
    grid: ".wx-table-container .wx-body",
    linkHandle: (id, side) => `.wx-bar[data-id="${id}"] .wx-link.wx-${side}`,
    background: ".wx-layout",
    rowText: (id) => `.wx-table-container .wx-row[data-id="${id}"]`,
  },
  dhtmlx: {
    timeline: ".gantt_task",
    grid: ".gantt_grid_data",
    linkHandle: (id, side) => `.gantt_task_line[data-task-id="${id}"] .gantt_link_control.task_${side}`,
    background: ".gantt_container",
    rowText: (id) => `.gantt_grid_data .gantt_row[data-task-id="${id}"]`,
  },
};

const nextFrames = (k = 2) => evaluate(`(async () => { for (let i = 0; i < ${k}; i++) await new Promise((r) => requestAnimationFrame(r)); })()`);

// ---------------------------------------------------------------------------------------------
// Tests

async function testBundle() {
  const dist = path.join(here, "dist");
  const manifest = JSON.parse(readFileSync(path.join(dist, ".vite", "manifest.json"), "utf8"));
  const closure = (key, seen = new Set()) => {
    if (seen.has(key)) return seen;
    seen.add(key);
    for (const dep of manifest[key].imports ?? []) closure(dep, seen);
    return seen;
  };
  const base = closure("index.html");
  const size = (file) => {
    const bytes = readFileSync(path.join(dist, file));
    return { file, raw: bytes.length, gzip: gzipSync(bytes).length };
  };
  const sum = (files) => files.reduce((acc, f) => ({ raw: acc.raw + f.raw, gzip: acc.gzip + f.gzip }), { raw: 0, gzip: 0 });
  const baseFiles = [...base].flatMap((k) => [manifest[k].file, ...(manifest[k].css ?? [])]).map(size);
  out({ test: "bundle", part: "base (React, harness, Keel tokens, both theme mappings)", files: baseFiles, js: sum(baseFiles.filter((f) => f.file.endsWith(".js"))), css: sum(baseFiles.filter((f) => f.file.endsWith(".css"))) });
  for (const [lib, entry] of [["svar", "src/svar.tsx"], ["dhtmlx", "src/dhtmlx.tsx"]]) {
    const own = [...closure(entry)].filter((k) => !base.has(k));
    const files = own.flatMap((k) => [manifest[k].file, ...(manifest[k].css ?? [])]).map(size);
    out({
      test: "bundle",
      lib,
      added: files,
      js: sum(files.filter((f) => f.file.endsWith(".js"))),
      css: sum(files.filter((f) => f.file.endsWith(".css"))),
      dateFns: sum(files.filter((f) => f.file.includes("date-fns"))),
    });
  }
}

async function testLoad() {
  const repeats = 7;
  for (const lib of LIBS) {
    for (const n of [1000, 5000]) {
      const runs = [];
      for (let r = 0; r < repeats; r++) {
        const load = await open(lib, n);
        check(load.taskCount === n, `${lib} holds ${load.taskCount} tasks, expected ${n}`);
        check(load.linkCount === (n / 100) * 97, `${lib} holds ${load.linkCount} links`);
        runs.push(load);
        if (r === 0) {
          // The chart takes real input once it reports interactive: click task 3's grid row.
          const row = await box(`spike.chart.rowElement(3)`);
          check(row, "row of task 3 rendered");
          await mouse("mouseMoved", row.x, row.y);
          await mouse("mousePressed", row.x, row.y);
          await mouse("mouseReleased", row.x, row.y);
          await sleep(300);
          const selected = await evaluate("spike.chart.selected()");
          check(selected.includes(3), `${lib}: click on row 3 did not select it (${JSON.stringify(selected)})`);
        }
      }
      const mti = runs.map((x) => x.mountToInteractive);
      const nti = runs.map((x) => x.navigationToInteractive);
      out({
        test: "load",
        lib,
        n,
        mountToInteractiveMs: { ...spread(mti), raw: mti.map(round1) },
        navigationToInteractiveMs: { ...spread(nti), raw: nti.map(round1) },
        mountToFirstBarsMs: runs.map((x) => round1(x.firstBars - x.mountStart)),
        renderedRows: runs[0].renderedRows,
        renderedBars: runs[0].renderedBars,
        longTasksAfterInteractive: runs.map((x) => x.longTasksAfterInteractive),
        clickSelectsRow: true,
      });
    }
  }
}

async function testScroll() {
  const repeats = 5;
  const wheels = 200;
  const delta = 100;
  for (const lib of LIBS) {
    for (const n of [1000, 5000]) {
      const runs = [];
      for (let r = 0; r < repeats; r++) {
        await open(lib, n);
        const timeline = await box(`document.querySelector(${JSON.stringify(SELECTORS[lib].timeline)})`);
        const { send } = await connect();
        await mouse("mouseMoved", timeline.x, timeline.y);
        await evaluate("spike.startFrameLog(null)");
        await sleep(200);
        for (let i = 0; i < wheels; i++) {
          await send("Input.dispatchMouseEvent", { type: "mouseWheel", x: timeline.x, y: timeline.y, deltaX: 0, deltaY: delta });
          await sleep(16);
        }
        await sleep(600);
        const log = await evaluate("spike.stopFrameLog()");
        assertNoExceptions();
        const tops = log.samples.map((s) => s.scrollTop);
        const finalTop = tops.at(-1);
        const maxTop = n * ROW - (await evaluate(`document.querySelector(${JSON.stringify(SELECTORS[lib].grid)}).getBoundingClientRect().height`));
        const expected = Math.min(wheels * delta, maxTop);
        check(finalTop >= 0.9 * expected, `${lib} ${n}: scrolled to ${finalTop}, expected about ${expected}`);
        // The rows under the grid's top edge after the scroll are the ones at that offset (not blank).
        const visible = await evaluate(`(() => {
          const g = document.querySelector(${JSON.stringify(SELECTORS[lib].grid)}).getBoundingClientRect();
          const el = document.elementFromPoint(g.left + 40, g.top + ${ROW} * 2.5)?.closest("[data-id], [data-task-id]");
          const id = Number(el?.dataset.id ?? el?.dataset.taskId);
          return { id, index: spike.fixture.tasks.findIndex((t) => t.id === id), top: spike.chart.scrollTop() };
        })()`);
        const expectedIndex = Math.floor(visible.top / ROW) + 2;
        check(Math.abs(visible.index - expectedIndex) <= 1, `${lib} ${n}: row under the grid top is index ${visible.index}, expected ${expectedIndex}`);
        // Frame intervals while the offset was changing.
        const first = log.samples.findIndex((s) => s.scrollTop > 0);
        let last = first;
        for (let i = first; i < log.samples.length; i++) if (log.samples[i].scrollTop !== log.samples[i - 1]?.scrollTop) last = i;
        const active = log.intervals.slice(first, last);
        check(active.length > 30, `${lib} ${n}: only ${active.length} frames while scrolling`);
        runs.push({
          frames: active.length,
          durationMs: round1(active.reduce((a, b) => a + b, 0)),
          medianMs: round1(median(active)),
          p95Ms: round1(quantile(active, 0.95)),
          maxMs: round1(Math.max(...active)),
          over33ms: active.filter((x) => x > 33.4).length,
          over50ms: active.filter((x) => x > 50).length,
          finalScrollTop: Math.round(finalTop),
        });
      }
      out({
        test: "scroll",
        lib,
        n,
        wheels,
        deltaPx: delta,
        droppedFramesOver33ms: runs.map((x) => x.over33ms),
        p95FrameMs: { ...spread(runs.map((x) => x.p95Ms)) },
        maxFrameMs: { ...spread(runs.map((x) => x.maxMs)) },
        runs,
      });
    }
  }
}

async function heapUsed() {
  const { send } = await connect();
  for (let i = 0; i < 3; i++) {
    await send("HeapProfiler.collectGarbage");
    await sleep(150);
  }
  const { usedSize } = await send("Runtime.getHeapUsage");
  const nodes = await evaluate("document.getElementsByTagName('*').length");
  return { usedMB: Math.round((usedSize / 1048576) * 100) / 100, domElements: nodes };
}

async function testHeap() {
  for (const lib of LIBS) {
    const runs = [];
    for (let r = 0; r < 3; r++) {
      await open(lib, 1000, "&mount=manual");
      const before = await heapUsed();
      await evaluate("spike.mount()");
      const mounted = await heapUsed();
      await evaluate("spike.unmount()");
      const after1 = await heapUsed();
      for (let i = 1; i < 10; i++) {
        await evaluate("spike.mount()");
        await evaluate("spike.unmount()");
      }
      const after10 = await heapUsed();
      check((await evaluate("spike.mountCount()")) === 10, "10 mounts");
      assertNoExceptions();
      runs.push({ before, mounted, after1, after10, retainedAfter10MB: round1(after10.usedMB - before.usedMB), growthCycles2to10MB: round1(after10.usedMB - after1.usedMB) });
    }
    out({ test: "heap", lib, n: 1000, retainedAfter10MB: runs.map((x) => x.retainedAfter10MB), growthCycles2to10MB: runs.map((x) => x.growthCycles2to10MB), runs });
  }
}

// One vetoed edit through the mock core command, logged per frame.
async function roundTrip(lib, scenario) {
  const { kind, mode, task, cells = 0, from, to, side = "right", targetSide = "left" } = scenario;
  await evaluate(`spike.setMode(${JSON.stringify(mode)})`);
  const roundsBefore = await evaluate("spike.rounds.length");
  const probe = kind === "link" ? from : task;
  const pre = await evaluate(`({ dates: spike.chart.taskDates(${probe}), links: spike.chart.linkElementCount(), hasLink: ${kind === "link" ? `spike.chart.hasLink(${from}, ${to})` : "null"} })`);
  const preBox = await box(`spike.chart.barElement(${probe})`);
  check(preBox && preBox.x > 0 && preBox.x < 1270 && preBox.y > 0 && preBox.y < 790, `bar of task ${probe} on screen: ${JSON.stringify(preBox)}`);
  await evaluate(`spike.startFrameLog(${probe})`);
  await sleep(100);
  if (kind === "link") {
    check(pre.hasLink === null, `no link ${from}->${to} before the test`);
    await mouse("mouseMoved", preBox.x, preBox.y);
    await sleep(100);
    const a = await box(`document.querySelector(${JSON.stringify(SELECTORS[lib].linkHandle(from, side))})`);
    const b = await box(`document.querySelector(${JSON.stringify(SELECTORS[lib].linkHandle(to, targetSide))})`);
    check(a && a.width > 0 && b && b.width > 0, "link handles located");
    if (lib === "svar") {
      // SVAR creates a link with two clicks: the source handle, then the target handle.
      await click(a);
      await sleep(100);
      await mouse("mouseMoved", (a.x + b.x) / 2, (a.y + b.y) / 2);
      await sleep(50);
      await click(b);
    } else {
      await drag(a, b);
    }
  } else {
    let start = { x: preBox.x, y: preBox.y };
    if (kind === "resize-end") {
      // Hover first: DHTMLX shows its resize handles on hover; SVAR resizes within a few px of the edge.
      await mouse("mouseMoved", preBox.x, preBox.y);
      await sleep(100);
      const handle = lib === "dhtmlx" ? await box(`spike.chart.barElement(${task}).querySelector(".gantt_task_drag.task_right")`) : null;
      start = handle && handle.width > 0 ? { x: handle.x, y: handle.y } : { x: preBox.left + preBox.width - 3, y: preBox.y };
    }
    await drag(start, { x: start.x + cells * CELL, y: start.y });
  }
  await sleep(500);
  const log = await evaluate("spike.stopFrameLog()");
  assertNoExceptions();
  const rounds = await evaluate("spike.rounds");
  check(rounds.length === roundsBefore + 1, `${lib} ${scenario.name}: ${rounds.length - roundsBefore} command(s) sent, expected 1 (drag not registered?)`);
  const rt = rounds.at(-1);
  check(rt.appliedAt !== undefined, "round trip finished");
  const dropAt = await evaluate("spike.lastMouseUp()");
  const between = log.samples.filter((s) => s.t > dropAt && s.t < rt.appliedAt);
  const after = log.samples.filter((s) => s.t >= rt.appliedAt);
  const result = { test: "roundtrip", lib, scenario: scenario.name, mode, requested: rt.change, answer: rt.result ?? rt.error, commandMs: round1(rt.answeredAt - rt.sentAt), dropToAppliedMs: round1(rt.appliedAt - dropAt), samplesBetweenDropAndApply: between.length };
  if (kind === "link") {
    check(rt.change.kind === "link" && rt.change.source === from && rt.change.target === to, `link request ${JSON.stringify(rt.change)}`);
    const post = await evaluate(`({ hasLink: spike.chart.hasLink(${from}, ${to}), links: spike.chart.linkElementCount() })`);
    const expectLink = mode === "fail" ? null : rt.change.type;
    check(post.hasLink === expectLink, `${lib} ${scenario.name}: link ${from}->${to} is ${post.hasLink}, expected ${expectLink}`);
    check(post.links === pre.links + (expectLink ? 1 : 0), `${lib} ${scenario.name}: ${post.links} link elements, expected ${pre.links + (expectLink ? 1 : 0)}`);
    Object.assign(result, {
      requestedType: rt.change.type,
      linkElements: { before: pre.links, after: post.links },
      framesWithoutLinkBetweenDropAndApply: between.filter((s) => s.links === pre.links).length,
      firstSampleAfterApplyShowsLink: after.length ? after[0].links === post.links : null,
    });
  } else {
    const requested = kind === "move" ? { start: pre.dates.start + cells, end: pre.dates.end + cells } : { start: pre.dates.start, end: pre.dates.end + cells };
    check(rt.change.kind === kind && rt.change.start === requested.start && rt.change.end === requested.end, `${lib} ${scenario.name}: request ${JSON.stringify(rt.change)}, expected ${JSON.stringify(requested)}`);
    const expected = mode === "fail" ? pre.dates : mode === "adjust" ? { start: requested.start + 1, end: requested.end + 1 } : requested;
    const postDates = await evaluate(`spike.chart.taskDates(${task})`);
    const postBox = await box(`spike.chart.barElement(${task})`);
    check(postDates.start === expected.start && postDates.end === expected.end, `${lib} ${scenario.name}: dates ${JSON.stringify(postDates)}, expected ${JSON.stringify(expected)}`);
    const expectedLeft = preBox.left + (expected.start - pre.dates.start) * CELL;
    const expectedWidth = preBox.width + (expected.end - expected.start - (pre.dates.end - pre.dates.start)) * CELL;
    check(Math.abs(postBox.left - expectedLeft) <= 2 && Math.abs(postBox.width - expectedWidth) <= 2, `${lib} ${scenario.name}: bar at ${round1(postBox.left)}/${round1(postBox.width)}, expected ${round1(expectedLeft)}/${round1(expectedWidth)}`);
    const atPreDrag = (s) => s.left !== null && Math.abs(s.left - preBox.left) <= 2 && Math.abs(s.width - preBox.width) <= 2;
    Object.assign(result, {
      preDrag: { left: round1(preBox.left), width: round1(preBox.width) },
      final: { left: round1(postBox.left), width: round1(postBox.width) },
      snapBackSamples: { raf: between.filter((s) => s.phase === "raf" && atPreDrag(s)).length, afterFrame: between.filter((s) => s.phase === "after" && atPreDrag(s)).length },
      positionsBetweenDropAndApply: [...new Set(between.map((s) => `${s.left}/${s.width}`))],
      firstSampleAfterApply: after[0] ? `${after[0].left}/${after[0].width}` : null,
    });
  }
  return result;
}

async function testRoundTrip() {
  for (const lib of LIBS) {
    await open(lib, 1000);
    const scenarios = [
      { name: "move, echo", kind: "move", mode: "echo", task: 3, cells: 3 },
      { name: "move, adjust", kind: "move", mode: "adjust", task: 3, cells: 2 },
      { name: "move, fail", kind: "move", mode: "fail", task: 3, cells: 3 },
      { name: "resize end, echo", kind: "resize-end", mode: "echo", task: 6, cells: 2 },
      { name: "resize end, adjust", kind: "resize-end", mode: "adjust", task: 6, cells: 1 },
      { name: "resize end, fail", kind: "resize-end", mode: "fail", task: 6, cells: 2 },
      { name: "link, echo", kind: "link", mode: "echo", from: 4, to: 7 },
      { name: "link, fail", kind: "link", mode: "fail", from: 5, to: 8 },
    ];
    for (const scenario of scenarios) out(await roundTrip(lib, scenario));
    if (lib === "dhtmlx") {
      await evaluate("spike.adapterState.preview = false");
      out(await roundTrip(lib, { name: "move, echo, without pending preview", kind: "move", mode: "echo", task: 7, cells: 3 }));
      await evaluate("spike.adapterState.preview = true");
    }
    await issue36(lib);
  }
}

// SVAR issue #36: a drag whose move and release land in one go. `fast` sends the move and the
// release without waiting for the first to be handled; `slow` waits 50 ms between them.
async function issue36(lib) {
  await evaluate(`spike.setMode("echo")`);
  const { send } = await connect();
  for (const pace of ["fast", "slow"]) {
    let registered = 0;
    let consistent = 0;
    const task = pace === "fast" ? 4 : 5;
    for (let i = 0; i < 10; i++) {
      const before = await evaluate("spike.rounds.length");
      const b = await box(`spike.chart.barElement(${task})`);
      check(b && b.x > 0 && b.x < 1270 && b.y > 0 && b.y < 790, `bar of task ${task} on screen: ${JSON.stringify(b)}`);
      const dx = (i % 2 === 0 ? 3 : -3) * CELL;
      await mouse("mouseMoved", b.x, b.y);
      await sleep(50);
      await mouse("mousePressed", b.x, b.y);
      if (pace === "fast") {
        await Promise.all([
          send("Input.dispatchMouseEvent", { type: "mouseMoved", x: b.x + dx, y: b.y, button: "left", buttons: 1 }),
          send("Input.dispatchMouseEvent", { type: "mouseReleased", x: b.x + dx, y: b.y, button: "left", clickCount: 1 }),
        ]);
      } else {
        await mouse("mouseMoved", b.x + dx, b.y, { buttons: 1 });
        await sleep(50);
        await mouse("mouseReleased", b.x + dx, b.y);
      }
      await sleep(300);
      if ((await evaluate("spike.rounds.length")) > before) registered++;
      // Whatever happened, the bar must sit where the library's dates put it.
      const state = await evaluate(`(() => { const d = spike.chart.taskDates(${task}); const r = spike.chart.barElement(${task}).getBoundingClientRect(); return { d, left: r.left, width: r.width }; })()`);
      if (Math.abs(state.width - (state.d.end - state.d.start) * CELL) <= 2) consistent++;
    }
    out({ test: "roundtrip", lib, scenario: `issue #36 check, ${pace} release`, dragsRegistered: `${registered}/10`, barMatchesDates: `${consistent}/10` });
  }
}

async function chartState(groups) {
  return evaluate(`(() => {
    const c = spike.chart;
    const parents = spike.fixture.tasks.filter((t) => t.level < 2).map((t) => t.id);
    return { scrollTop: c.scrollTop(), selected: c.selected(), closed: parents.filter((id) => !c.isOpen(id)), checkedGroupsOpen: ${JSON.stringify(groups)}.map((id) => c.isOpen(id)) };
  })()`);
}

async function testExternal() {
  for (const lib of LIBS) {
    await open(lib, 1000);
    const fixture = await evaluate("spike.fixture.tasks.map((t) => [t.id, t.level, t.parent])");
    // Rows of project 2: their first leaves fall in the first weeks, so their bars are in view.
    const topIndex = 100;
    await evaluate(`spike.chart.scrollTo(${topIndex * ROW})`);
    await nextFrames(3);
    const selectedIndex = fixture.findIndex(([, level], i) => i >= topIndex + 4 && level === 2);
    const selectedId = fixture[selectedIndex][0];
    await evaluate(`spike.chart.select(${selectedId})`);
    // Collapse one group inside the viewport below the selection and two far below it.
    const groups = fixture.filter(([, level], i) => level === 1 && i > selectedIndex).map(([id]) => id);
    const collapse = [groups[0], groups[30], groups[60]];
    for (const id of collapse) await evaluate(`spike.chart.setOpen(${id}, false)`);
    await nextFrames(3);
    const s0 = await chartState(collapse);
    check(s0.selected.includes(selectedId) && s0.closed.length === 3 && Math.abs(s0.scrollTop - topIndex * ROW) <= ROW, `${lib}: setup state ${JSON.stringify(s0)}`);
    // 100 leaves: the selected one, the leaves in view, the leaves inside the collapsed groups, then
    // every 7th leaf.
    const leaves = fixture.filter(([, level]) => level === 2);
    const pick = new Set([selectedId]);
    for (const [id, , parent] of leaves) if (collapse.includes(parent) && pick.size < 40) pick.add(id);
    for (const [id] of leaves.filter((_, i) => i % 7 === 0)) if (pick.size < 100) pick.add(id);
    const ids = [...pick];
    check(ids.length === 100, "100 tasks picked");
    for (const how of ["stream", "batch"]) {
      const expected = await evaluate(`${JSON.stringify(ids)}.map((id) => { const d = spike.chart.taskDates(id); return [id, d.start + 1, d.end + 1]; })`);
      const viewed = await box(`spike.chart.barElement(${selectedId})`);
      await evaluate(`(async () => {
        for (const [id, start, end] of ${JSON.stringify(expected)}) {
          spike.chart.applyExternal(id, start, end);
          if (${how === "stream"}) await new Promise((r) => setTimeout(r, 0));
        }
      })()`);
      await nextFrames(3);
      await sleep(200);
      assertNoExceptions();
      const wrong = await evaluate(`${JSON.stringify(expected)}.filter(([id, start, end]) => { const d = spike.chart.taskDates(id); return d.start !== start || d.end !== end; }).length`);
      check(wrong === 0, `${lib} ${how}: ${wrong} of 100 changes not applied`);
      const moved = await box(`spike.chart.barElement(${selectedId})`);
      check(Math.abs(moved.left - viewed.left - CELL) <= 2, `${lib} ${how}: selected task's bar moved ${round1(moved.left - viewed.left)} px, expected ${CELL}`);
      const s1 = await chartState(collapse);
      out({
        test: "external",
        lib,
        how,
        changes: 100,
        applied: 100 - wrong,
        selectedBarMovedPx: round1(moved.left - viewed.left),
        before: s0,
        after: s1,
        scrollKept: s1.scrollTop === s0.scrollTop,
        selectionKept: JSON.stringify(s1.selected) === JSON.stringify(s0.selected),
        expandedStateKept: JSON.stringify(s1.closed) === JSON.stringify(s0.closed),
      });
    }
  }
}

async function themeSample(lib) {
  return evaluate(`(() => {
    const color = (el, prop) => el ? getComputedStyle(el)[prop] : null;
    const bar = spike.chart.barElement(3);
    return {
      htmlDark: document.documentElement.classList.contains("dark"),
      chartBackground: color(document.querySelector(${JSON.stringify(SELECTORS[lib].background)}), "backgroundColor"),
      barBackground: color(bar, "backgroundColor"),
      barText: color(bar?.querySelector(".wx-content, .gantt_task_content"), "color"),
      rowText: color(document.querySelector(${JSON.stringify(SELECTORS[lib].rowText(3))}), "color"),
      mountCount: spike.mountCount(),
      sameChart: window.__chartBefore === spike.chart && spike.chart.root.isConnected && spike.chart.root.dataset.marker === "before-toggle",
    };
  })()`);
}

async function testTheme() {
  const { send } = await connect();
  for (const lib of LIBS) {
    await open(lib, 1000);
    await evaluate(`spike.setDark(false); window.__chartBefore = spike.chart; spike.chart.root.dataset.marker = "before-toggle"`);
    await nextFrames(3);
    const light = await themeSample(lib);
    let shot = await send("Page.captureScreenshot", { format: "png" });
    writeFileSync(path.join(shotDir, `${lib}-light.png`), Buffer.from(shot.data, "base64"));
    await evaluate("spike.setDark(true)");
    await nextFrames(3);
    await sleep(300);
    const dark = await themeSample(lib);
    shot = await send("Page.captureScreenshot", { format: "png" });
    writeFileSync(path.join(shotDir, `${lib}-dark.png`), Buffer.from(shot.data, "base64"));
    await evaluate("spike.setDark(false)");
    assertNoExceptions();
    check(dark.htmlDark && !light.htmlDark, "dark class toggled");
    check(dark.sameChart && dark.mountCount === light.mountCount, `${lib}: chart was remounted by the theme switch`);
    check(dark.chartBackground !== light.chartBackground && dark.barBackground !== light.barBackground && dark.rowText !== light.rowText, `${lib}: chart colours did not change`);
    out({ test: "theme", lib, light, dark, remounted: false, screenshots: [`${lib}-light.png`, `${lib}-dark.png`] });
  }
}

async function testGaps() {
  for (const lib of LIBS) {
    await open(lib, 1000);
    out(await roundTrip(lib, { name: "link start-to-start drawn in the UI", kind: "link", mode: "echo", from: 4, to: 7, side: "left", targetSide: "left" }));
    out(await roundTrip(lib, { name: "link finish-to-finish drawn in the UI", kind: "link", mode: "echo", from: 5, to: 8, side: "right", targetSide: "right" }));
    const before = await evaluate("spike.chart.linkElementCount()");
    await evaluate(`spike.chart.applyExternalLink(91, 9, 11, "s2s"); spike.chart.applyExternalLink(92, 9, 12, "e2e"); spike.chart.applyExternalLink(93, 10, 12, "s2e")`);
    await nextFrames(3);
    const types = await evaluate(`[spike.chart.hasLink(9, 11), spike.chart.hasLink(9, 12), spike.chart.hasLink(10, 12)]`);
    const after = await evaluate("spike.chart.linkElementCount()");
    check(JSON.stringify(types) === JSON.stringify(["s2s", "e2e", "s2e"]), `${lib}: external link types ${JSON.stringify(types)}`);
    out({ test: "gaps", lib, check: "s2s, e2e, s2e links applied from the core", typesHeld: types, linkElements: { before, after } });

    // Grid row reorder: drag task 5's row down by two and a half rows.
    const reordersBefore = await evaluate("spike.adapterState.reorders.length");
    const order = `[...document.querySelectorAll(${JSON.stringify(lib === "svar" ? ".wx-table-container .wx-row" : ".gantt_grid_data .gantt_row")})].slice(0, 12).map((r) => Number(r.dataset.id ?? r.dataset.taskId))`;
    const orderBefore = await evaluate(order);
    const row = await box(`spike.chart.rowElement(5)`);
    await drag({ x: row.left + 60, y: row.y }, { x: row.left + 60, y: row.y + ROW * 2.5 }, 15);
    await sleep(400);
    const reorders = (await evaluate("spike.adapterState.reorders")).slice(reordersBefore);
    const orderAfter = await evaluate(order);
    assertNoExceptions();
    out({ test: "gaps", lib, check: "grid row reorder by drag (vetoed by the adapter)", reportedMoves: reorders, rowOrderBefore: orderBefore, rowOrderAfter: orderAfter });
  }
}

async function testNetwork() {
  for (const lib of LIBS) {
    await open(lib, 1000);
    await sleep(500);
    const origins = await evaluate(`[...new Set(performance.getEntriesByType("resource").map((e) => new URL(e.name).origin))]`);
    const links = await evaluate(`[...document.querySelectorAll("link[href]")].map((l) => l.href)`);
    out({ test: "network", lib, resourceOrigins: origins, linkElements: links });
  }
}

const run = { bundle: testBundle, load: testLoad, scroll: testScroll, heap: testHeap, roundtrip: testRoundTrip, external: testExternal, theme: testTheme, gaps: testGaps, network: testNetwork };
for (const name of tests) {
  if (!run[name]) throw new Error(`unknown test ${name}; known: ${ALL.join(", ")}`);
  if (name !== "bundle") {
    const version = await evaluate("navigator.userAgent");
    if (name === tests.find((t) => t !== "bundle")) out({ test: "environment", userAgent: version, devicePixelRatio: await evaluate("devicePixelRatio"), viewport: await evaluate("[innerWidth, innerHeight]") });
  }
  await run[name]();
}
cdp?.ws.close();
