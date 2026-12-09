// Reproduces, in the running spike shell (WebView2), DHTMLX Gantt's default edit paths that do not
// pass the adapter's veto hooks (`onBeforeTaskChanged` for move and resize, `onBeforeLinkAdd`,
// `onBeforeRowDragEnd`), with real mouse input over the Chrome DevTools Protocol. For each path it
// prints what changed in the chart and how many commands the adapter sent to the mock core.
// Start `vite preview` and the shell as `run.sh` does, then:
//
//   node spikes/gantt/edit-paths.mjs <devtools-port>
//
// Each path runs on a fresh page with 1,000 tasks. The script throws when a step's precondition
// does not hold (the dialog or lightbox did not open, the element was not found).
const BASE = "http://localhost:1547/";
const [port = "9547"] = process.argv.slice(2);

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const out = (record) => console.log(JSON.stringify(record));
function check(condition, message) {
  if (!condition) throw new Error(`precondition failed: ${message}`);
}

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
  ws.addEventListener("message", (event) => {
    const message = JSON.parse(event.data);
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
  cdp = { ws, send };
  return cdp;
}

async function evaluate(expression) {
  const { send } = await connect();
  const { result, exceptionDetails } = await send("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
  if (exceptionDetails) throw new Error(`${expression.slice(0, 200)}: ${exceptionDetails.exception?.description ?? exceptionDetails.text}`);
  return result.value;
}

let runCounter = 0;
async function open() {
  const { send } = await connect();
  const url = `${BASE}?lib=dhtmlx&n=1000&edit-paths=${++runCounter}`;
  await send("Page.navigate", { url });
  const deadline = Date.now() + 60_000;
  for (;;) {
    const ready = await evaluate(`location.href === ${JSON.stringify(url)} && !!window.spike && window.spike.load !== null`).catch(() => false);
    if (ready) return;
    if (Date.now() > deadline) throw new Error(`page ${url} not ready within 60 s`);
    await sleep(100);
  }
}

async function mouse(type, x, y, extra = {}) {
  const { send } = await connect();
  await send("Input.dispatchMouseEvent", { type, x, y, button: type === "mouseMoved" && !extra.buttons ? "none" : "left", clickCount: 1, ...extra });
}

async function click(at) {
  await mouse("mouseMoved", at.x, at.y);
  await sleep(30);
  await mouse("mousePressed", at.x, at.y);
  await mouse("mouseReleased", at.x, at.y);
}

async function doubleClick(at) {
  await mouse("mouseMoved", at.x, at.y);
  await sleep(30);
  await mouse("mousePressed", at.x, at.y, { clickCount: 1 });
  await mouse("mouseReleased", at.x, at.y, { clickCount: 1 });
  await mouse("mousePressed", at.x, at.y, { clickCount: 2 });
  await mouse("mouseReleased", at.x, at.y, { clickCount: 2 });
}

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

// Centre of the first visible element matching `selector`, or null.
const box = (selector) =>
  evaluate(`(() => {
    for (const el of document.querySelectorAll(${JSON.stringify(selector)})) {
      const r = el.getBoundingClientRect();
      if (r.width > 0 && r.height > 0 && getComputedStyle(el).visibility !== "hidden") return { x: r.left + r.width / 2, y: r.top + r.height / 2, width: r.width, height: r.height };
    }
    return null;
  })()`);

async function waitFor(selector, what) {
  const deadline = Date.now() + 5_000;
  for (;;) {
    const at = await box(selector);
    if (at) return at;
    if (Date.now() > deadline) throw new Error(`precondition failed: ${what} (${selector}) did not appear within 5 s`);
    await sleep(50);
  }
}

const commands = () => evaluate("spike.rounds.length");
const CONFIRM_OK = ".gantt_modal_box .gantt_popup_button[data-result='true']";
const LIGHTBOX = ".gantt_cal_light";

async function linkDoubleClick() {
  await open();
  const link = await evaluate(`(() => {
    const timeline = document.querySelector(".gantt_task").getBoundingClientRect();
    for (const el of document.querySelectorAll(".gantt_task_link")) {
      const line = el.querySelector(".gantt_line_wrapper");
      const r = line && line.getBoundingClientRect();
      if (r && r.width > 4 && r.left > timeline.left && r.right < timeline.right && r.top > timeline.top && r.bottom < timeline.bottom)
        return { id: el.getAttribute("data-link-id"), x: r.left + r.width / 2, y: r.top + r.height / 2 };
    }
    return null;
  })()`);
  check(link, "a horizontal link segment inside the timeline");
  const before = { links: await evaluate("spike.chart.linkCount()"), commands: await commands() };
  await doubleClick(link);
  const ok = await waitFor(CONFIRM_OK, "DHTMLX's link-delete confirm");
  const dialogText = await evaluate(`document.querySelector(".gantt_modal_box").innerText.replace(/\\s+/g, " ").trim()`);
  await click(ok);
  await sleep(300);
  const after = { links: await evaluate("spike.chart.linkCount()"), commands: await commands() };
  const stillThere = await evaluate(`!!document.querySelector('.gantt_task_link[data-link-id="${link.id}"]')`);
  out({ test: "edit-paths", path: "double-click a link, OK in DHTMLX's confirm", linkId: link.id, dialogText, before, after, linkElementStillRendered: stillThere });
}

async function lightboxDelete() {
  await open();
  const id = 5;
  const bar = await box(`.gantt_task_line[data-task-id="${id}"] .gantt_task_content`);
  check(bar, `task ${id}'s bar`);
  const before = { tasks: await evaluate("spike.chart.taskCount()"), commands: await commands() };
  await doubleClick(bar);
  await waitFor(LIGHTBOX, "DHTMLX's lightbox");
  const lightboxOpened = true;
  await click(await waitFor(`${LIGHTBOX} .gantt_delete_btn_set`, "the lightbox's Delete button"));
  const ok = await waitFor(CONFIRM_OK, "DHTMLX's task-delete confirm");
  const dialogText = await evaluate(`document.querySelector(".gantt_modal_box").innerText.replace(/\\s+/g, " ").trim()`);
  await click(ok);
  await sleep(300);
  const after = { tasks: await evaluate("spike.chart.taskCount()"), commands: await commands() };
  const rowStillRendered = await evaluate(`!!spike.chart.rowElement(${id})`);
  out({ test: "edit-paths", path: "double-click a bar, Delete and OK in DHTMLX's lightbox", taskId: id, lightboxOpened, dialogText, before, after, rowStillRendered });
}

async function lightboxSave() {
  await open();
  const id = 6;
  const rowText = () => evaluate(`spike.chart.rowElement(${id}).innerText.replace(/\\s+/g, " ").trim()`);
  const bar = await box(`.gantt_task_line[data-task-id="${id}"] .gantt_task_content`);
  check(bar, `task ${id}'s bar`);
  const before = { row: await rowText(), commands: await commands() };
  await doubleClick(bar);
  await waitFor(LIGHTBOX, "DHTMLX's lightbox");
  await click(await waitFor(`${LIGHTBOX} textarea`, "the lightbox's description field"));
  const { send } = await connect();
  await send("Input.insertText", { text: " edited" });
  await click(await waitFor(`${LIGHTBOX} .gantt_save_btn_set`, "the lightbox's Save button"));
  await sleep(300);
  const after = { row: await rowText(), commands: await commands() };
  out({ test: "edit-paths", path: "double-click a bar, type in DHTMLX's lightbox, Save", taskId: id, before, after });
}

async function progressDrag() {
  await open();
  const id = 7;
  const progressWidth = () => evaluate(`document.querySelector('.gantt_task_line[data-task-id="${id}"] .gantt_task_progress').style.width`);
  const bar = await box(`.gantt_task_line[data-task-id="${id}"]`);
  check(bar, `task ${id}'s bar`);
  await mouse("mouseMoved", bar.x, bar.y);
  await sleep(100);
  const knob = await waitFor(`.gantt_task_line[data-task-id="${id}"] .gantt_task_progress_drag`, "the progress knob");
  const before = { progressWidth: await progressWidth(), commands: await commands() };
  await drag(knob, { x: knob.x + bar.width / 2, y: knob.y });
  await sleep(300);
  const after = { progressWidth: await progressWidth(), commands: await commands() };
  out({ test: "edit-paths", path: "drag the progress knob", taskId: id, before, after });
}

for (const run of [linkDoubleClick, lightboxDelete, lightboxSave, progressDrag]) await run();
cdp?.ws.close();
