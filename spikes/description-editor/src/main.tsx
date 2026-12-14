// The spike page. It mounts one candidate editor at a time inside React 19 Strict Mode and exposes
// `window.__spike`, which measure.mjs drives over the Chrome DevTools Protocol. Open the page with
// `?c=tiptap|codemirror|textarea&f=<fixture file name>&dark=1` to look at an editor by hand.
import { loaders } from "@entry";
import { StrictMode, useCallback, useEffect, useState } from "react";
import { createRoot, type Root } from "react-dom/client";
import { flushSync } from "react-dom";
import { changedLines, lineDiff, minimalChange } from "./diff";
import { allFixtures, edgeFixtures, fileFixtures } from "./fixtures";
import type { Candidate, EditorHandle, RefreshMode } from "./candidates/types";
import "./theme.css";

const params = new URLSearchParams(location.search);
const strict = params.get("strict") !== "0";

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
const frame = () => new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));

const consoleLog: { level: string; text: string }[] = [];
for (const level of ["error", "warn"] as const) {
  const original = console[level].bind(console);
  console[level] = (...args: unknown[]) => {
    consoleLog.push({ level, text: args.map(String).join(" ").slice(0, 300) });
    original(...args);
  };
}
window.addEventListener("error", (event) => consoleLog.push({ level: "uncaught", text: String(event.message) }));
window.addEventListener("unhandledrejection", (event) =>
  consoleLog.push({ level: "unhandledrejection", text: String(event.reason) }),
);

interface Session {
  candidate: Candidate;
  root: Root;
  host: HTMLElement;
  handle: EditorHandle | null;
  saves: string[];
  readyCalls: number;
  setCore: (text: string, mode: RefreshMode) => void;
}

let session: Session | null = null;

function Harness({ candidate, initial, s }: { candidate: Candidate; initial: string; s: Session }) {
  const [core, setCoreState] = useState<{ text: string; mode: RefreshMode }>({ text: initial, mode: "replace" });
  useEffect(() => {
    s.setCore = (text, mode) => flushSync(() => setCoreState({ text, mode }));
  }, [s]);
  const onReady = useCallback(
    (handle: EditorHandle) => {
      s.handle = handle;
      s.readyCalls++;
    },
    [s],
  );
  const onChange = useCallback((text: string) => void s.saves.push(text), [s]);
  return (
    <div className="app">
      <div className="toolbar">
        <button id="before">Before the editor</button>
        <span>{candidate.name}</span>
      </div>
      <candidate.Component value={core.text} refreshMode={core.mode} onChange={onChange} onReady={onReady} />
      <div className="toolbar">
        <button id="after">After the editor</button>
      </div>
    </div>
  );
}

async function load(name: string): Promise<Candidate> {
  // Own keys only: an inherited name such as "constructor" must not be called (CodeQL js/unvalidated-dynamic-method-call).
  const loader = Object.hasOwn(loaders, name) ? loaders[name] : undefined;
  if (!loader) throw new Error(`candidate ${name} is not in this build`);
  return loader();
}

async function mount(name: string, text: string): Promise<void> {
  if (session) throw new Error("an editor is already mounted");
  const candidate = await load(name);
  const host = document.createElement("div");
  document.getElementById("app")?.appendChild(host);
  const root = createRoot(host);
  const s: Session = { candidate, root, host, handle: null, saves: [], readyCalls: 0, setCore: () => {} };
  session = s;
  const tree = <Harness candidate={candidate} initial={text} s={s} />;
  flushSync(() => root.render(strict ? <StrictMode>{tree}</StrictMode> : tree));
  const deadline = performance.now() + 5000;
  while (!s.handle && performance.now() < deadline) await sleep(10);
  if (!s.handle) throw new Error(`${name} did not report ready within 5 s`);
  await frame();
  await sleep(50);
}

async function unmount(): Promise<void> {
  if (!session) return;
  const { root, host } = session;
  session = null;
  flushSync(() => root.unmount());
  host.remove();
  await frame();
}

function need(): Session {
  if (!session?.handle) throw new Error("no editor is mounted");
  return session;
}

const domCounts = () => ({
  prosemirror: document.querySelectorAll(".ProseMirror").length,
  codemirror: document.querySelectorAll(".cm-editor").length,
  textarea: document.querySelectorAll("textarea").length,
});

function edgeAccepted(name: string) {
  return edgeFixtures.some((f) => f.name === name);
}

async function roundTrips(name: string) {
  // "codemirror+eol" is CodeMirror with the line ending of each text detected and kept.
  const eolAware = name.endsWith("+eol");
  const candidate = await load(eolAware ? name.slice(0, -4) : name);
  return allFixtures.map((fixture) => {
    const out = eolAware ? (candidate.roundTripEolAware as (text: string) => string)(fixture.text) : candidate.roundTrip(fixture.text);
    const identical = out === fixture.text;
    const again = eolAware ? (candidate.roundTripEolAware as (text: string) => string)(out) : candidate.roundTrip(out);
    let firstDiff = -1;
    if (!identical) {
      firstDiff = 0;
      while (firstDiff < out.length && firstDiff < fixture.text.length && out[firstDiff] === fixture.text[firstDiff]) {
        firstDiff++;
      }
    }
    return {
      fixture: fixture.name,
      group: fixture.group,
      identical,
      // Loading the saved text and saving it again changes nothing more.
      stableAfterFirstSave: again === out,
      inLength: fixture.text.length,
      outLength: out.length,
      changedLines: identical ? 0 : changedLines(fixture.text, out),
      lines: fixture.text.split("\n").length,
      firstDiff,
      // The lines that differ (at most 10 of each, cut to 70 characters).
      removedLines: identical ? [] : lineDiff(fixture.text, out).removed.slice(0, 10).map((l) => l.slice(0, 70)),
      addedLines: identical ? [] : lineDiff(fixture.text, out).added.slice(0, 10).map((l) => l.slice(0, 70)),
    };
  });
}

async function edits(name: string) {
  const candidate = await load(name);
  return allFixtures
    .filter((f) => f.editAfter !== null)
    .map((fixture) => {
      const after = fixture.editAfter as string;
      const out = candidate.editOnce(fixture.text, after);
      const at = fixture.text.indexOf(after) + after.length;
      const ideal = fixture.text.slice(0, at) + "X" + fixture.text.slice(at);
      const change = minimalChange(fixture.text, out);
      return {
        fixture: fixture.name,
        group: fixture.group,
        exact: out === ideal,
        changedLines: changedLines(fixture.text, out),
        lines: fixture.text.split("\n").length,
        removedChars: change.fromEnd - change.start,
        addedChars: change.toEnd - change.start,
      };
    });
}

async function cycles(name: string, text: string, count: number) {
  const before = consoleLog.length;
  const saves: number[] = [];
  const maxEditors: number[] = [];
  const ready: number[] = [];
  for (let i = 0; i < count; i++) {
    await mount(name, text);
    maxEditors.push(Object.values(domCounts()).reduce((a, b) => a + b, 0));
    saves.push(need().saves.length);
    ready.push(need().readyCalls);
    await unmount();
  }
  return {
    count,
    editorsPerMount: [...new Set(maxEditors)],
    savesDuringMount: [...new Set(saves)],
    // onReady is called from an effect: twice in development Strict Mode, once otherwise.
    readyCallsPerMount: [...new Set(ready)],
    leftover: domCounts(),
    consoleEntries: consoleLog.slice(before),
  };
}

function a11y() {
  const editable =
    document.querySelector<HTMLElement>(".ProseMirror") ??
    document.querySelector<HTMLElement>(".cm-content") ??
    document.querySelector<HTMLElement>("textarea");
  if (!editable) throw new Error("no editable element");
  const attr = (n: string) => editable.getAttribute(n);
  return {
    tag: editable.tagName.toLowerCase(),
    role: attr("role"),
    ariaLabel: attr("aria-label"),
    ariaMultiline: attr("aria-multiline"),
    contenteditable: attr("contenteditable"),
    tabindex: attr("tabindex"),
    spellcheck: attr("spellcheck"),
  };
}

function styles() {
  const editable =
    document.querySelector<HTMLElement>(".ProseMirror") ??
    document.querySelector<HTMLElement>(".cm-content") ??
    document.querySelector<HTMLElement>("textarea");
  if (!editable) throw new Error("no editable element");
  const surface = document.querySelector<HTMLElement>(".editor-surface") as HTMLElement;
  const cs = getComputedStyle(editable);
  const link = document.querySelector<HTMLElement>(".ProseMirror a, .cm-link, .textarea-preview a");
  // Every distinct text colour in the editor (and in the textarea candidate's preview).
  const colors = new Map<string, string>();
  for (const el of document.querySelectorAll<HTMLElement>(".editor-surface *, .textarea-preview, .textarea-preview *")) {
    const hasText = Array.from(el.childNodes).some((n) => n.nodeType === Node.TEXT_NODE && n.textContent?.trim());
    if (hasText) colors.set(getComputedStyle(el).color, el.tagName.toLowerCase() + (el.className ? `.${String(el.className).split(" ")[0]}` : ""));
  }
  return {
    textColors: Object.fromEntries(colors),
    dark: document.documentElement.classList.contains("dark"),
    color: cs.color,
    surfaceBackground: getComputedStyle(surface).backgroundColor,
    caretColor: cs.caretColor,
    link: link ? getComputedStyle(link).color : null,
    colorScheme: getComputedStyle(document.documentElement).colorScheme,
  };
}

const spike = {
  strict,
  fixtureNames: allFixtures.map((f) => f.name),
  fileFixtureCount: fileFixtures.length,
  edgeFixtureCount: edgeFixtures.length,
  fixtureText: (name: string) => allFixtures.find((f) => f.name === name)?.text ?? null,
  isEdge: edgeAccepted,
  roundTrips,
  edits,
  mount,
  unmount,
  cycles,
  domCounts,
  consoleLog: () => consoleLog.slice(),
  a11y,
  styles,
  setTheme: (dark: boolean) => {
    document.documentElement.classList.toggle("dark", dark);
  },
  // Operations on the mounted editor.
  text: () => need().handle?.getText() as string,
  saves: () => need().saves.slice(),
  clearSaves: () => {
    need().saves.length = 0;
  },
  readyCalls: () => need().readyCalls,
  focus: () => need().handle?.focus(),
  placeCaretAfter: (needle: string) => need().handle?.placeCaretAfter(needle),
  caret: () => need().handle?.caret(),
  setCore: async (text: string, mode: RefreshMode) => {
    need().setCore(text, mode);
    await frame();
    await sleep(30);
  },
  activeElement: () => {
    const el = document.activeElement as HTMLElement | null;
    return el ? `${el.tagName.toLowerCase()}${el.id ? `#${el.id}` : ""}${el.className ? `.${String(el.className).split(" ")[0]}` : ""}` : null;
  },
};

declare global {
  interface Window {
    __spike: typeof spike;
  }
}
window.__spike = spike;

const initial = params.get("c");
if (initial) {
  if (params.get("dark") === "1") spike.setTheme(true);
  const text = allFixtures.find((f) => f.name === params.get("f"))?.text ?? allFixtures[0].text;
  void mount(initial, text);
}
