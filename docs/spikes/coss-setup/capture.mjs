// Drives the running Keel WebView2 window over the Chrome DevTools Protocol and captures the
// sample screen in both themes. Start the app first:
//
//   WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9333 \
//     pnpm --dir apps/desktop tauri dev
//
// then run `node docs/spikes/coss-setup/capture.mjs [port] [outDir]` (Node >= 22, built-in WebSocket).
import { writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const port = process.argv[2] ?? "9333";
const outDir = process.argv[3] ?? path.dirname(fileURLToPath(import.meta.url));

const targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
const page = targets.find((t) => t.type === "page" && t.url.startsWith("http://localhost:1420"));
if (!page) throw new Error(`no Keel page on port ${port}: ${JSON.stringify(targets)}`);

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
function send(method, params = {}) {
  const id = ++nextId;
  ws.send(JSON.stringify({ id, method, params }));
  return new Promise((resolve, reject) => pending.set(id, { resolve, reject }));
}
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

async function evaluate(expression) {
  const { result, exceptionDetails } = await send("Runtime.evaluate", {
    expression,
    returnByValue: true,
    awaitPromise: true,
  });
  if (exceptionDetails) throw new Error(`${expression}: ${JSON.stringify(exceptionDetails)}`);
  return result.value;
}

// Clicks the first element matching `selector` (and containing `text`, if given) with real mouse input.
async function click(selector, text) {
  const box = await evaluate(`(() => {
    const el = [...document.querySelectorAll(${JSON.stringify(selector)})].find(
      (candidate) => ${JSON.stringify(text ?? null)} === null
        || candidate.textContent.includes(${JSON.stringify(text ?? "")}),
    );
    if (!el) return null;
    const r = el.getBoundingClientRect();
    return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
  })()`);
  if (!box) throw new Error(`not found: ${selector} ${text ?? ""}`);
  for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) {
    await send("Input.dispatchMouseEvent", { type, ...box, button: "left", clickCount: 1 });
  }
  await sleep(400);
}

async function key(keyName, code, keyCode, modifiers = 0) {
  for (const type of ["rawKeyDown", "keyUp"]) {
    await send("Input.dispatchKeyEvent", {
      type,
      key: keyName,
      code,
      windowsVirtualKeyCode: keyCode,
      modifiers,
    });
  }
  await sleep(400);
}
const escape = () => key("Escape", "Escape", 27);

async function screenshot(name) {
  const { data } = await send("Page.captureScreenshot", { format: "png" });
  await writeFile(path.join(outDir, `${name}.png`), Buffer.from(data, "base64"));
  console.log(`wrote ${name}.png`);
}

const state = () =>
  evaluate(`({
    htmlClass: document.documentElement.className,
    stored: localStorage.getItem("keel.theme"),
    bodyBackground: getComputedStyle(document.body).backgroundColor,
    bodyColor: getComputedStyle(document.body).color,
    colorScheme: getComputedStyle(document.documentElement).colorScheme,
    fontFamily: getComputedStyle(document.body).fontFamily,
    marker: window.__keelNoReload === true,
  })`);

await send("Page.enable");
await send("Runtime.enable");
await evaluate("window.__keelNoReload = true");
console.log("initial", await state());

for (const theme of ["light", "dark"]) {
  await click(`[aria-label="${theme === "light" ? "Light" : "Dark"} theme"]`);
  console.log(theme, await state());

  await click("button", "Show toast");
  await sleep(400);
  await screenshot(`${theme}-sample`);

  await click('[aria-label="More actions"]');
  await screenshot(`${theme}-menu`);
  await escape();

  await click("button", "New task");
  await screenshot(`${theme}-dialog`);
  await escape();

  await key("k", "KeyK", 75, 2 /* Ctrl */);
  await screenshot(`${theme}-command`);
  await escape();
}

// System mode follows the OS preference, emulated here through prefers-color-scheme.
await click('[aria-label="System theme"]');
for (const scheme of ["dark", "light"]) {
  await send("Emulation.setEmulatedMedia", {
    features: [{ name: "prefers-color-scheme", value: scheme }],
  });
  await sleep(300);
  console.log(`system, OS ${scheme}`, await state());
}
await send("Emulation.setEmulatedMedia", { features: [] });

// Persistence across a reload.
await click('[aria-label="Dark theme"]');
await send("Page.reload");
await sleep(2500);
console.log("after reload with dark stored", await state());

const fonts = await evaluate(`document.fonts.ready.then(() => ({
  inter: document.fonts.check('16px "Inter Variable"'),
  geistMono: document.fonts.check('16px "Geist Mono Variable"'),
  fontRequests: performance.getEntriesByType("resource")
    .filter((e) => e.name.includes(".woff2"))
    .map((e) => new URL(e.name).origin),
}))`);
console.log("fonts", { ...fonts, fontRequests: [...new Set(fonts.fontRequests)] });

// Leave the dev profile as it was: no stored choice.
await evaluate(`localStorage.removeItem("keel.theme")`);
ws.close();
