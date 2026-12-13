// Measures the three description editor candidates in the running spike shell (WebView2) over the
// Chrome DevTools Protocol, with real key events, and prints every result as one JSON line per
// record. `run.sh` builds the spike, starts the server and the shell and calls this; by hand:
//
//   node spikes/description-editor/measure.mjs <devtools-port> <base-url> [tests ...]
//
// tests: roundtrip | edit | lifecycle | refresh | undotrace | keyboard | theme | bundle | deps   (none means all)
// `bundle` and `deps` need no browser. Every test asserts its own preconditions and throws when one
// does not hold, so a printed number is never from a run that did not do what it says.
import { execFileSync } from "node:child_process";
import { mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { brotliCompressSync, gzipSync } from "node:zlib";

const here = path.dirname(fileURLToPath(import.meta.url));
const shotDir = path.join(here, "screenshots");

const [port = "9548", base = "http://localhost:1548/", ...requested] = process.argv.slice(2);
const ALL = ["roundtrip", "edit", "lifecycle", "refresh", "undotrace", "keyboard", "theme", "bundle", "deps"];
const tests = requested.length ? requested : ALL;
const CANDIDATES = ["tiptap", "codemirror", "textarea"];

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const out = (record) => console.log(JSON.stringify(record));
function check(condition, message) {
  if (!condition) throw new Error(`precondition failed: ${message}`);
}

// ---------------------------------------------------------------------------------------------
// DevTools connection

let cdp = null;
async function connect() {
  if (cdp) return cdp;
  const targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
  const page = targets.find((t) => t.type === "page" && t.url.startsWith(new URL(base).origin));
  if (!page) throw new Error(`no spike page on port ${port}: ${JSON.stringify(targets)}`);
  const ws = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => {
    ws.addEventListener("open", resolve, { once: true });
    ws.addEventListener("error", reject, { once: true });
  });
  let nextId = 0;
  const pending = new Map();
  const exceptions = [];
  const waiters = [];
  ws.addEventListener("message", (event) => {
    const message = JSON.parse(event.data);
    if (message.method === "Runtime.exceptionThrown") {
      const d = message.params.exceptionDetails;
      exceptions.push(d.exception?.description ?? d.text);
    }
    if (message.method) for (const w of waiters.splice(0)) w(message);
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
  cdp = { ws, send, exceptions, waiters };
  return cdp;
}

async function evaluate(expression) {
  const { send } = await connect();
  const { result, exceptionDetails } = await send("Runtime.evaluate", {
    expression,
    returnByValue: true,
    awaitPromise: true,
  });
  if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
  return result.value;
}

const call = (fn, ...args) => evaluate(`window.__spike.${fn}(${args.map((a) => JSON.stringify(a)).join(", ")})`);

async function open(query = "") {
  const { send } = await connect();
  await send("Page.navigate", { url: `${base}${query}` });
  const deadline = Date.now() + 60000;
  for (;;) {
    await sleep(300);
    try {
      if ((await evaluate("typeof window.__spike")) === "object") return;
    } catch {
      // the page is still navigating
    }
    check(Date.now() < deadline, `${base}${query} did not expose window.__spike within 60 s`);
  }
}

// Vite's dev server optimizes a dependency the first time a page imports it and then reloads the
// page. Importing every candidate once, then reloading, keeps that out of the measurements.
async function warm() {
  await open();
  for (const name of CANDIDATES) {
    try {
      await call("roundTrips", name);
    } catch {
      // a reload from the optimizer ends the call; the next open() starts clean
      await sleep(2000);
      await open();
    }
  }
  await sleep(1500);
  await open();
}

// ---------------------------------------------------------------------------------------------
// Input

async function key(spec) {
  const { send } = await connect();
  const { key: k, code, vk, modifiers = 0, text, commands } = spec;
  const base = { key: k, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk, modifiers };
  await send("Input.dispatchKeyEvent", { type: text ? "keyDown" : "rawKeyDown", ...base, text, unmodifiedText: text, commands });
  await send("Input.dispatchKeyEvent", { type: "keyUp", ...base });
}
const typeText = async (text) => {
  for (const ch of text) await key({ key: ch, text: ch, code: "", vk: ch.toUpperCase().charCodeAt(0) });
};
const KEYS = {
  tab: { key: "Tab", code: "Tab", vk: 9 },
  shiftTab: { key: "Tab", code: "Tab", vk: 9, modifiers: 8 },
  enter: { key: "Enter", code: "Enter", vk: 13, text: "\r" },
  undo: { key: "z", code: "KeyZ", vk: 90, modifiers: 2, commands: ["undo"] },
  bold: { key: "b", code: "KeyB", vk: 66, modifiers: 2 },
};

// ---------------------------------------------------------------------------------------------
// Tests

const fixtureText = (name) => call("fixtureText", name);

async function testRoundtrip() {
  await open();
  const summary = {};
  for (const name of [...CANDIDATES, "codemirror+eol"]) {
    const rows = await call("roundTrips", name);
    check(rows.length === 22, `expected 22 fixtures, got ${rows.length}`);
    for (const row of rows) out({ test: "roundtrip", candidate: name, ...row });
    const files = rows.filter((r) => r.group === "file");
    const edge = rows.filter((r) => r.group === "edge");
    summary[name] = {
      fileIdentical: `${files.filter((r) => r.identical).length}/${files.length}`,
      edgeIdentical: `${edge.filter((r) => r.identical).length}/${edge.length}`,
      allIdentical: `${rows.filter((r) => r.identical).length}/${rows.length}`,
      stableAfterFirstSave: `${rows.filter((r) => r.stableAfterFirstSave).length}/${rows.length}`,
    };
  }
  out({ test: "roundtrip", summary });
}

async function testEdit() {
  await open();
  for (const name of CANDIDATES) {
    const rows = await call("edits", name);
    for (const row of rows) out({ test: "edit", candidate: name, ...row });
    const files = rows.filter((r) => r.group === "file");
    out({
      test: "edit",
      candidate: name,
      summary: {
        fixtures: rows.length,
        exactlyOneInsertedChar: rows.filter((r) => r.exact).length,
        fileFixturesWithCollateralRewrite: files.filter((r) => !r.exact).length + `/${files.length}`,
        medianLinesRewrittenOfFile: median(files.map((r) => r.changedLines / r.lines)),
      },
    });
  }
}

function median(xs) {
  const s = [...xs].sort((a, b) => a - b);
  return Math.round((s.length % 2 ? s[(s.length - 1) / 2] : (s[s.length / 2 - 1] + s[s.length / 2]) / 2) * 1000) / 1000;
}

async function gc() {
  const { send } = await connect();
  await send("HeapProfiler.enable");
  await send("HeapProfiler.collectGarbage");
  await send("HeapProfiler.collectGarbage");
  await sleep(200);
  return (await send("Runtime.getHeapUsage")).usedSize;
}

async function testLifecycle() {
  const text = await fixtureText("11-realistic.md");
  for (const strict of [1, 0]) {
    await open(`?strict=${strict}`);
    for (const name of CANDIDATES) {
      await call("cycles", name, text, 2); // warm-up
      const before = await gc();
      const result = await call("cycles", name, text, 10);
      const after = await gc();
      const logged = await call("consoleLog");
      out({
        test: "lifecycle",
        candidate: name,
        strictMode: strict === 1,
        heapDeltaKB: Math.round((after - before) / 1024),
        pageExceptions: (await connect()).exceptions.length,
        consoleErrorsAndWarnings: logged.length,
        ...result,
      });
    }
  }
}

// Tiptap focuses in an animation frame, so wait until the editor reports focus before typing.
async function placeCaret(needle) {
  await call("placeCaretAfter", needle);
  const deadline = Date.now() + 2000;
  while (!(await call("caret")).focused) {
    check(Date.now() < deadline, "the editor did not take focus within 2 s");
    await sleep(25);
  }
}

async function press(spec) {
  await key(spec);
  await sleep(40);
}

async function testRefresh() {
  await open();
  // 11-realistic.md does not survive Tiptap's save and load unchanged a second time; 12-simple.md does.
  for (const [fixture, anchor] of [["11-realistic.md", "Der Import schlägt fehl"], ["12-simple.md", "second paragraph"]]) {
  const original = await fixtureText(fixture);
  for (const name of CANDIDATES) {
    for (const mode of ["replace", "preserve"]) {
      for (const scenario of ["remote-before-caret", "remote-after-caret", "same-text-echo"]) {
        await call("mount", name, original);
        await call("focus");
        await placeCaret(anchor);
        await typeText("XY");
        const typedSaves = (await call("saves")).length;
        const local = await call("text");
        check(local.includes(`${anchor.slice(-4)}XY`), `${name}/${mode}/${scenario}: typed text is not in the editor (XY at ${local.indexOf("XY")}, caret ${JSON.stringify(await call("caret"))}, active ${await call("activeElement")}, console ${JSON.stringify(await call("consoleLog"))})`);
        check(typedSaves >= 2, `${name}: expected one save per typed character, got ${typedSaves}`);
        const caretBefore = await call("caret");
        check(caretBefore.focused, `${name}: editor is not focused before the refresh`);
        const remote =
          scenario === "remote-before-caret"
            ? `REMOTE first line\n\n${local}`
            : scenario === "remote-after-caret"
              ? `${local}\n\nREMOTE last line\n`
              : local;
        await call("setCore", remote, mode);
        const caretAfter = await call("caret");
        const refreshed = await call("text");
        const savesAfterRefresh = (await call("saves")).length;
        // Let CodeMirror and ProseMirror close the undo group of "XY" before the next keystroke.
        await sleep(700);
        await typeText("Z");
        const afterZ = await call("text");
        await press(KEYS.undo);
        const afterUndo1 = await call("text");
        await press(KEYS.undo);
        const afterUndo2 = await call("text");
        out({
          test: "refresh",
          fixture,
          candidate: name,
          mode,
          scenario,
          caretKept: caretAfter.before === caretBefore.before && caretAfter.after === caretBefore.after,
          caretBefore: `${caretBefore.before}|${caretBefore.after}`,
          caretAfter: `${caretAfter.before}|${caretAfter.after}`,
          focusKept: caretAfter.focused,
          remoteTextPresent: refreshed.includes("REMOTE"),
          typedTextPresent: refreshed.includes("XY"),
          savesDuringRefresh: savesAfterRefresh - typedSaves,
          nextKeystrokeLandsAtCaret: afterZ.includes("XYZ"),
          // First undo: only the typed "Z" goes. Second undo: the earlier "XY" goes and the remote
          // text stays (unless the remote change itself is in the undo history).
          undo1RemovedOnlyZ: afterUndo1.includes("XY") && !afterUndo1.includes("XYZ") && afterUndo1.replace("XY", "XYZ") === afterZ,
          undo2RemovedTyping: !afterUndo2.includes("XY"),
          undo2KeptRemoteText: scenario === "same-text-echo" ? null : afterUndo2.includes("REMOTE"),
        });
        await call("unmount");
      }
    }
  }
  }
}

// Prints the text after every step of one refresh scenario, to see which undo removes what.
async function testUndoTrace() {
  await open();
  const original = await fixtureText("12-simple.md");
  for (const name of ["tiptap", "codemirror"]) {
    await call("mount", name, original);
    await placeCaret("second paragraph");
    await typeText("XY");
    const local = await call("text");
    await call("setCore", `REMOTE first line\n\n${local}`, "preserve");
    await sleep(700);
    await typeText("Z");
    const steps = { afterZ: await call("text") };
    for (const n of [1, 2, 3]) {
      await press(KEYS.undo);
      steps[`undo${n}`] = await call("text");
    }
    out({ test: "undotrace", candidate: name, steps });
    await call("unmount");
  }
}

async function axOf(selector) {
  const { send } = await connect();
  const { root } = await send("DOM.getDocument", { depth: 0 });
  const { nodeId } = await send("DOM.querySelector", { nodeId: root.nodeId, selector });
  check(nodeId, `${selector} not found`);
  const { node } = await send("DOM.describeNode", { nodeId });
  const { nodes } = await send("Accessibility.getPartialAXTree", { backendNodeId: node.backendNodeId, fetchRelatives: false });
  const ax = nodes[0];
  return { role: ax.role?.value, name: ax.name?.value ?? null, ignored: ax.ignored === true };
}

async function testKeyboard() {
  await open();
  const original = await fixtureText("11-realistic.md");
  for (const name of CANDIDATES) {
    await call("mount", name, original);
    const selector = { tiptap: ".ProseMirror", codemirror: ".cm-content", textarea: "textarea" }[name];
    const attributes = await call("a11y");
    const ax = await axOf(selector);

    await evaluate("document.getElementById('before').focus()");
    await press(KEYS.tab);
    const afterTabIn = await call("activeElement");
    await placeCaret("Der Import schlägt fehl");
    await press(KEYS.tab);
    const afterTabInParagraph = await call("activeElement");
    await call("unmount");

    // Tab inside the second item of an ordered list: does it leave the editor or change the text?
    await call("mount", name, original);
    await placeCaret("Import starten");
    const textBeforeTabInList = await call("text");
    await press(KEYS.tab);
    const listTab = { active: await call("activeElement"), textChanged: (await call("text")) !== textBeforeTabInList };
    await call("unmount");

    // Shift+Tab from the button after the editor returns to it; Ctrl+B around one typed letter.
    await call("mount", name, original);
    await evaluate("document.getElementById('after').focus()");
    await press(KEYS.shiftTab);
    const afterShiftTab = await call("activeElement");
    await placeCaret("Zusammenfassung");
    await press(KEYS.bold);
    await typeText("B");
    await press(KEYS.bold);
    const boldText = await call("text");
    out({
      test: "keyboard",
      candidate: name,
      attributes,
      accessibilityTree: ax,
      tabFromButtonLandsOn: afterTabIn,
      tabFromParagraphLandsOn: afterTabInParagraph,
      tabInListItem: listTab,
      shiftTabFromNextButtonLandsOn: afterShiftTab,
      ctrlBWrapsInBold: /\*\*B\*\*/.test(boldText),
    });
    await call("unmount");
  }
}

const SHOT_CLIP = `(() => { const r = document.querySelector('.app').getBoundingClientRect(); return { x: r.x, y: r.y, width: r.width, height: Math.min(r.height, 700) }; })()`;

async function testTheme() {
  await open();
  const original = await fixtureText("11-realistic.md");
  mkdirSync(shotDir, { recursive: true });
  const { send } = await connect();
  // The colour reaches the page as a call argument, not as code (CodeQL js/bad-code-sanitization).
  const toRgb = async (color) => {
    const { result: page } = await send("Runtime.evaluate", { expression: "globalThis" });
    const { result, exceptionDetails } = await send("Runtime.callFunctionOn", {
      objectId: page.objectId,
      functionDeclaration: `function (color) { const c = document.createElement('canvas').getContext('2d', { willReadFrequently: true }); c.fillStyle = '#000'; c.fillStyle = color; c.fillRect(0, 0, 1, 1); return Array.from(c.getImageData(0, 0, 1, 1).data.slice(0, 3)); }`,
      arguments: [{ value: color }],
      returnByValue: true,
    });
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    return result.value;
  };
  const luminance = ([r, g, b]) => {
    const f = (v) => ((v /= 255) <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
    return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
  };
  const contrast = (a, b) => {
    const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
    return Math.round(((hi + 0.05) / (lo + 0.05)) * 100) / 100;
  };
  for (const name of CANDIDATES) {
    await call("mount", name, original);
    await call("focus");
    await placeCaret("Zusammenfassung");
    for (const dark of [false, true]) {
      await call("setTheme", dark);
      await sleep(250);
      const s = await call("styles");
      check(s.dark === dark, "theme class not applied");
      const fg = await toRgb(s.color);
      const bg = await toRgb(s.surfaceBackground);
      const link = s.link ? await toRgb(s.link) : null;
      let lowest = { contrast: Infinity, color: null, element: null };
      for (const [color, element] of Object.entries(s.textColors)) {
        const c = contrast(await toRgb(color), bg);
        if (c < lowest.contrast) lowest = { contrast: c, color: await toRgb(color), element };
      }
      const clip = await evaluate(SHOT_CLIP);
      const shot = await send("Page.captureScreenshot", { format: "png", clip: { ...clip, scale: 1 } });
      const file = path.join(shotDir, `${name}-${dark ? "dark" : "light"}.png`);
      writeFileSync(file, Buffer.from(shot.data, "base64"));
      out({
        test: "theme",
        candidate: name,
        dark,
        textColor: fg,
        surfaceColor: bg,
        textContrast: contrast(fg, bg),
        linkContrast: link ? contrast(link, bg) : null,
        distinctTextColors: Object.keys(s.textColors).length,
        lowestTextContrast: lowest,
        colorScheme: s.colorScheme,
        screenshot: path.relative(path.join(here, "..", ".."), file).replaceAll("\\", "/"),
      });
    }
    await call("setTheme", false);
    await call("unmount");
  }
}

// Gzip and brotli size of every file a production build wrote, summed by type.
function sizes(dir) {
  const totals = { js: { files: 0, raw: 0, gzip: 0, brotli: 0 }, css: { files: 0, raw: 0, gzip: 0, brotli: 0 } };
  const walk = (d) => {
    for (const entry of readdirSync(d)) {
      const full = path.join(d, entry);
      if (statSync(full).isDirectory()) walk(full);
      else {
        const type = entry.endsWith(".js") ? "js" : entry.endsWith(".css") ? "css" : null;
        if (!type) continue;
        const bytes = readFileSync(full);
        totals[type].files++;
        totals[type].raw += bytes.length;
        totals[type].gzip += gzipSync(bytes, { level: 9 }).length;
        totals[type].brotli += brotliCompressSync(bytes).length;
      }
    }
  };
  walk(path.join(dir, "assets"));
  return totals;
}

function testBundle() {
  const baseline = sizes(path.join(here, "dist-none"));
  out({ test: "bundle", build: "none (harness, React, fixtures, tokens)", ...baseline });
  for (const name of CANDIDATES) {
    const s = sizes(path.join(here, `dist-${name}`));
    out({
      test: "bundle",
      build: name,
      ...s,
      added: {
        jsGzipKB: round((s.js.gzip - baseline.js.gzip) / 1024),
        cssGzipKB: round((s.css.gzip - baseline.css.gzip) / 1024),
        totalGzipKB: round((s.js.gzip + s.css.gzip - baseline.js.gzip - baseline.css.gzip) / 1024),
        jsRawKB: round((s.js.raw - baseline.js.raw) / 1024),
        totalBrotliKB: round((s.js.brotli + s.css.brotli - baseline.js.brotli - baseline.css.brotli) / 1024),
      },
    });
  }
}
const round = (v) => Math.round(v * 10) / 10;

// Runtime packages each candidate brings in: the dependency closure of its direct dependencies,
// minus what React and the harness already need.
function testDeps() {
  const tree = JSON.parse(
    execFileSync("pnpm", ["ls", "--prod", "--depth", "Infinity", "--json"], { cwd: here, encoding: "utf8", shell: true }),
  )[0];
  const licenseOf = new Map();
  const listing = execFileSync("pnpm", ["licenses", "list", "--prod", "--json"], { cwd: here, encoding: "utf8", shell: true });
  for (const [license, packages] of Object.entries(JSON.parse(listing.slice(listing.indexOf("{"))))) {
    for (const p of packages) for (const v of p.versions) licenseOf.set(`${p.name}@${v}`, license);
  }
  const closure = (node, seen = new Map()) => {
    for (const [name, dep] of Object.entries(node.dependencies ?? {})) {
      const id = `${name}@${dep.version}`;
      if (seen.has(id)) continue;
      seen.set(id, licenseOf.get(id) ?? null);
      closure(dep, seen);
    }
    return seen;
  };
  const groups = {
    tiptap: ["@tiptap/core", "@tiptap/extension-list", "@tiptap/extension-table", "@tiptap/markdown", "@tiptap/pm", "@tiptap/react", "@tiptap/starter-kit"],
    codemirror: ["@codemirror/commands", "@codemirror/lang-markdown", "@codemirror/language", "@codemirror/state", "@codemirror/view", "@lezer/highlight"],
    textarea: ["marked"],
  };
  const shared = new Set([...closure({ dependencies: { react: tree.dependencies.react, "react-dom": tree.dependencies["react-dom"] } }).keys()]);
  for (const [name, direct] of Object.entries(groups)) {
    const seen = closure({ dependencies: Object.fromEntries(direct.map((d) => [d, tree.dependencies[d]])) });
    const own = [...seen].filter(([id]) => !shared.has(id));
    out({
      test: "deps",
      candidate: name,
      packages: own.length,
      directVersions: Object.fromEntries(direct.map((d) => [d, tree.dependencies[d].version])),
      licenses: [...new Set(own.map(([, license]) => license))].sort(),
    });
  }
}

const runners = {
  roundtrip: testRoundtrip,
  edit: testEdit,
  lifecycle: testLifecycle,
  refresh: testRefresh,
  keyboard: testKeyboard,
  theme: testTheme,
  undotrace: testUndoTrace,
  bundle: testBundle,
  deps: testDeps,
};
const NEEDS_BROWSER = new Set(["undotrace", "roundtrip", "edit", "lifecycle", "refresh", "keyboard", "theme"]);

if (tests.some((t) => NEEDS_BROWSER.has(t))) {
  await warm();
  const { send } = await connect();
  out({
    test: "environment",
    userAgent: await evaluate("navigator.userAgent"),
    location: await evaluate("location.href"),
    version: (await send("Browser.getVersion")).product,
  });
}
for (const t of tests) {
  check(runners[t], `unknown test ${t}`);
  await runners[t]();
}
const errors = cdp ? cdp.exceptions : [];
out({ test: "done", pageExceptions: errors.length, first: errors[0] ?? null });
cdp?.ws.close();
