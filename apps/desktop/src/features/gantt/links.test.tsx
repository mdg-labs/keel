// The links of the Gantt chart: the project's dependencies drawn between the bars, a violated one
// marked, a link dragged from the end of a bar to another and removed with Delete or the menu, each
// sent to the core as one command. The chart is drawn in the week scale, in which a day is 72 / 7
// pixels wide and the whole of the seeded range is in view.
import { clearMocks } from "@tauri-apps/api/mocks";
import { Gantt, type GanttStatic } from "dhtmlx-gantt";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { toastManager } from "@/components/ui/toast";
import { dependency } from "@/features/item-detail/dependencies/test-seed";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { refuse } from "@/test/mock-core";
import { setViewport } from "@/test/viewport";
import {
  addItem,
  barOf,
  DHTMLX_DIALOGS,
  DOING,
  failReads,
  linkIds,
  linkOf,
  NOW,
  resetKeys,
  rowIds,
  rowOf,
  seed,
  seedLinks,
  type Shell,
  chartSettled,
  DRAWN_WITHIN,
  untilDrawn,
} from "./test-support";

const DAY_PX = 72 / 7;

/**
 * What the tests see of the library behind the chart: the instance, how many link drags ended
 * (which tells a drag that did not take, because the chart was drawn again under it, from one
 * that took), and what a test adds to an instance that is made.
 */
const library: {
  instance: GanttStatic | null;
  drags: number;
  onInstance: ((instance: GanttStatic) => void) | null;
} = { instance: null, drags: 0, onInstance: null };

beforeEach(async () => {
  library.instance = null;
  library.drags = 0;
  library.onInstance = null;
  const original = Gantt.getGanttInstance.bind(Gantt);
  vi.spyOn(Gantt, "getGanttInstance").mockImplementation((...args) => {
    const instance = original(...args);
    library.instance = instance;
    instance.attachEvent("onLinkDragEnd", () => {
      library.drags += 1;
    });
    library.onInstance?.(instance);
    return instance;
  });
  resetKeys();
  await setViewport(1280, 800);
  vi.useFakeTimers({ now: NOW, toFake: ["Date"] });
  installMatchMedia(false);
  window.localStorage.clear();
});

afterEach(async () => {
  toastManager.close();
  await cleanup();
  clearMocks();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  document.documentElement.classList.remove("dark");
  document.querySelector("style[data-testid=link-ends]")?.remove();
  window.localStorage.clear();
});

/** The computed colour a CSS colour expression resolves to, read off a probe so that colour spaces compare equal. */
function colorOf(expression: string): string {
  const probe = document.createElement("div");
  probe.style.backgroundColor = expression;
  document.body.append(probe);
  const color = getComputedStyle(probe).backgroundColor;
  probe.remove();
  return color;
}

const settle = () => new Promise<void>((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve())));
const pause = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

/** The type of the core query a cache entry holds, as `items` or `list_children`. */
const queryType = (query: { queryKey: readonly unknown[] }) => (query.queryKey[1] as { type?: string } | undefined)?.type ?? "";

/** Two frames: what React and the chart were told to draw is drawn. */
const settled = () =>
  new Promise<void>((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve())));

/** Waits until the chart has not changed for 200 ms: it is drawn again for reasons of its own (the size of the pane) while a page is busy. */
async function quiet() {
  // The clock of the page stands still in these tests (`Date` is faked), so time is read from `performance`.
  let changed = performance.now();
  const observer = new MutationObserver(() => {
    changed = performance.now();
  });
  observer.observe(document.body, { subtree: true, childList: true, attributes: true });
  const until = performance.now() + 3000;
  while (performance.now() - changed < 200 && performance.now() < until) await pause(50);
  observer.disconnect();
}

/**
 * The ends of the bars are shown on hover and only reachable while the bar is hovered; a test
 * that drags from one needs it to be there when the pointer goes down, whatever the chart was
 * drawn again for in between, so it keeps them shown (`pointOf` still hovers the bar). The tooltip
 * of the hovered bar, which is there when the drag comes late, lies on the rows below, where the
 * pointer jumps to in one step, which a pointer that moves would push ahead of it: it lets the
 * pointer through.
 */
function showEnds() {
  const style = document.createElement("style");
  style.dataset.testid = "link-ends";
  style.textContent = `.gantt_container .gantt_link_control { pointer-events: auto !important; }
.gantt_container .gantt_link_control div { display: block !important; }
.gantt_tooltip { pointer-events: none !important; }`;
  document.head.append(style);
  return () => style.remove();
}

/** The chart of the project with the items and dependencies of `seedLinks`, with every link drawn. */
async function chart(options: { readOnly?: boolean; path?: string } = {}) {
  const shell = seed({ readOnly: options.readOnly });
  seedLinks(shell);
  const app = await renderApp(options.path ?? "/projects/p1/gantt");
  await untilDrawn(() => {
    expect(rowIds()).toHaveLength(5);
    expect(linkIds()).toEqual(["dep1", "dep2"]);
  });
  return { shell, ...app };
}

const commands = (shell: Shell, type: string) =>
  shell.callsOf(`core_execute:${type}`).map((call) => (call.payload as { command: unknown }).command);
const toast = (title: string) => page.getByText(title, { exact: true });
const undo = () => page.getByRole("button", { name: "Undo", exact: true });
const announcer = () => document.querySelector("[data-testid=gantt-announcer]")?.textContent;

/** Holds the answers of a call until the returned function runs. */
function hold(shell: Shell, key: string) {
  let release = () => {};
  shell.state.gates.set(
    key,
    new Promise<void>((resolve) => {
      release = resolve;
    }),
  );
  return () => release();
}

/**
 * The parts of a drawn link: its arrow, which is the place to point at (the lines of two links leaving
 * the same bar run over one another), and its lines.
 */
const arrowOf = (id: string) => linkOf(id)?.querySelector<HTMLElement>(".gantt_link_arrow") as HTMLElement;
const segmentsOf = (id: string) => [...(linkOf(id)?.querySelectorAll<HTMLElement>(".gantt_line_wrapper > div") ?? [])];

/** The centre of an element's box, vertically. */
const middleOf = (element: Element) => {
  const box = element.getBoundingClientRect();
  return box.top + box.height / 2;
};

/** The handle at an end of a bar, which is there while the pointer is over the bar. */
async function pointOf(id: string, end: "start" | "end") {
  await chartSettled();
  return vi.waitFor(
    async () => {
      const bar = barOf(id) as HTMLElement;
      await userEvent.hover(bar);
      // The chart may have been drawn again during a slow hover, which replaces the bar.
      await chartSettled();
      const point = bar.querySelector<HTMLElement>(`.gantt_link_control.task_${end}_date .gantt_link_point`);
      if (!point?.isConnected || point.getBoundingClientRect().width === 0) {
        throw new Error(`the ${end} point of ${id} is not in the document`);
      }
      return point;
    },
    { timeout: DRAWN_WITHIN },
  );
}

/**
 * Drags from the finish of the bar `from` to the bar `to`, which makes a finish-to-start link. A
 * drag that the chart was drawn again under did not take and left nothing behind (the library
 * counts a drag when it ends): it is made again, up to six times, once the chart is settled.
 */
async function dragLink(from: string, to: string) {
  const before = library.drags;
  const hide = showEnds();
  try {
    for (let attempt = 0; attempt < 6 && library.drags === before; attempt += 1) {
      const source = await pointOf(from, "end");
      const target = barOf(to) as HTMLElement;
      const box = target.getBoundingClientRect();
      await userEvent.dragAndDrop(source, target, {
        targetPosition: { x: 4, y: box.height / 2 },
        force: true,
      } as never);
      await pause(50);
    }
  } finally {
    hide();
  }
  expect(library.drags).toBeGreaterThan(before);
}

/**
 * What the library does when a drag of a link ends on a bar: it adds the link it made (`addLink`),
 * which is the event the view answers. The tests that are about what the view does with it, and not
 * about the pointer, make that call themselves; `dragLink` drives the pointer.
 */
function dropLink(from: string, to: string, type = "0") {
  library.instance?.addLink({ source: from, target: to, type } as never);
}

/**
 * Moves the pointer onto the arrow of a link, from a place that is not on one (an earlier test may
 * have left it there, and a pointer that does not move enters nothing), and a little further after
 * the delay with which the library hides the tooltip of what the pointer left: it shows the tooltip
 * of the link on a move over it that follows that, as a hand moves.
 */
async function pointAt(id: string) {
  await chartSettled();
  await userEvent.hover(rowOf("a") as HTMLElement);
  await userEvent.hover(arrowOf(id), { force: true, position: { x: 2, y: 3 } } as never);
  await pause(80);
  await userEvent.hover(arrowOf(id), { force: true, position: { x: 3, y: 4 } } as never);
}

/** Selects the link by a click on its arrow. */
async function select(id: string) {
  await chartSettled();
  await userEvent.click(arrowOf(id), { force: true } as never);
  await vi.waitFor(() => expect(linkOf(id)?.classList.contains("keel-link-selected")).toBe(true));
}

const timeline = () => document.querySelector(".gantt_task_bg") as HTMLElement;

/** Whether the chart would pick up a drag of the bar `id`, which it does not while an edit holds the turn. */
const takesDrag = (id: string) => library.instance?.callEvent("onBeforeTaskDrag", [id, "move"]);

/** The pointer goes down in the bar `id`, moves `days` days to the right and comes up. */
async function moveBar(id: string, days: number) {
  const bar = barOf(id) as HTMLElement;
  const box = bar.getBoundingClientRect();
  const lane = timeline().getBoundingClientRect();
  await userEvent.dragAndDrop(bar, timeline(), {
    sourcePosition: { x: box.width / 2, y: box.height / 2 },
    targetPosition: { x: box.left + box.width / 2 + days * DAY_PX - lane.left, y: box.top + box.height / 2 - lane.top },
    force: true,
  } as never);
}

/**
 * Moves the bar `id` of a settled chart by `days` days. With `shell`, a drag that sent no change
 * (the chart was drawn again under it) is made again, up to three times.
 */
async function dragBar(id: string, days: number, shell?: Shell) {
  const sent = () => (shell ? commands(shell, "update_item").length : 0);
  const before = sent();
  for (let attempt = 0; attempt < 3 && (attempt === 0 || sent() === before); attempt += 1) {
    await chartSettled();
    await moveBar(id, days);
    if (!shell) return;
    await pause(150);
  }
}

describe("drawing the dependencies", () => {
  it("draws every dependency of the project as a link from the end of one bar to the start of the other", async () => {
    await chart();
    for (const [id, from, to] of [
      ["dep1", "a", "b"],
      ["dep2", "a", "c"],
    ] as const) {
      const start = (barOf(from) as HTMLElement).getBoundingClientRect();
      const end = (barOf(to) as HTMLElement).getBoundingClientRect();
      // The link leaves the predecessor's row to the right of its bar and arrives at the successor's row, on its left.
      const first = linkOf(id)?.querySelector(".gantt_line_wrapper") as HTMLElement;
      expect(middleOf(first)).toBeGreaterThan(start.top);
      expect(middleOf(first)).toBeLessThan(start.bottom);
      expect(first.getBoundingClientRect().left).toBeGreaterThanOrEqual(start.right - 12);
      const arrow = arrowOf(id).getBoundingClientRect();
      expect(middleOf(arrowOf(id))).toBeGreaterThan(end.top);
      expect(middleOf(arrowOf(id))).toBeLessThan(end.bottom);
      expect(arrow.right).toBeGreaterThan(end.left - 12);
      expect(arrow.right).toBeLessThan(end.left + 12);
    }
    expect(linkIds()).toEqual(["dep1", "dep2"]);
  });

  it("draws a kept link in the muted colour and the foreground colour on hover, and a violated one dashed in the destructive colour, in light and dark", async () => {
    await chart();
    const kept = linkOf("dep1") as HTMLElement;
    const violated = linkOf("dep2") as HTMLElement;
    expect(kept.classList.contains("keel-link-violated")).toBe(false);
    expect(violated.classList.contains("keel-link-violated")).toBe(true);
    const dashed = (id: string) => segmentsOf(id).map((segment) => getComputedStyle(segment).backgroundImage);
    expect(dashed("dep1").every((image) => image === "none")).toBe(true);
    expect(dashed("dep2").length).toBeGreaterThan(0);
    expect(dashed("dep2").every((image) => image.includes("repeating-linear-gradient"))).toBe(true);

    for (const theme of ["light", "dark"]) {
      document.documentElement.classList.toggle("dark", theme === "dark");
      await settle();
      expect(getComputedStyle(arrowOf("dep1")).color, theme).toBe(colorOf("var(--muted-foreground)"));
      expect(getComputedStyle(arrowOf("dep2")).color, theme).toBe(colorOf("var(--destructive)"));
      // The dashes are the same colour: the gradient names the colour it was drawn in.
      expect(dashed("dep2")[0], theme).toContain(colorOf("var(--destructive)"));
    }

    // Hovering turns a kept link to the foreground colour, and a violated one stays red.
    await pointAt("dep1");
    await vi.waitFor(() => expect(getComputedStyle(arrowOf("dep1")).color).toBe(colorOf("var(--foreground)")));
    await pointAt("dep2");
    await settle();
    expect(getComputedStyle(arrowOf("dep2")).color).toBe(colorOf("var(--destructive)"));
  });

  it("says in the tooltip of a violated link why it is, and in that of a kept one what it joins", async () => {
    await chart();
    await pointAt("dep2");
    await vi.waitFor(() => expect(document.querySelector(".gantt_tooltip")?.textContent).toBe("KEEL-3 starts before KEEL-1 is due"));
    await pointAt("dep1");
    await vi.waitFor(() => expect(document.querySelector(".gantt_tooltip")?.textContent).toBe("KEEL-2 waits for KEEL-1"));
    // The same words name the link to assistive technology.
    expect(linkOf("dep2")?.getAttribute("aria-label")).toBe("Dependency: KEEL-3 starts before KEEL-1 is due");
    expect(linkOf("dep1")?.getAttribute("aria-label")).toBe("Dependency: KEEL-2 waits for KEEL-1");
  });

  it("escapes the text of a tooltip, which holds what the core answered", async () => {
    const shell = seed();
    seedLinks(shell);
    // The key of the successor, which a person cannot normally choose, is the worst case.
    (shell.state.items.find((item) => item.id === "c") as { key: string }).key = "<b>KEEL-3</b>";
    await renderApp("/projects/p1/gantt");
    await untilDrawn(() => expect(linkIds()).toEqual(["dep1", "dep2"]));
    await pointAt("dep2");
    await vi.waitFor(() => expect(document.querySelector(".gantt_tooltip")).not.toBeNull());
    expect(document.querySelector(".gantt_tooltip")?.querySelector("b")).toBeNull();
    expect(document.querySelector(".gantt_tooltip")?.textContent).toBe("<b>KEEL-3</b> starts before KEEL-1 is due");
  });
});

describe("a bar moved or resized", () => {
  it("turns a link violated when the successor is moved to start before the predecessor is due, and kept again when it is moved back", async () => {
    const { shell } = await chart();
    expect(linkOf("dep1")?.classList.contains("keel-link-violated")).toBe(false);
    // `b` starts on 8 December and `a` is due on the 5th: three days earlier is the 5th.
    await dragBar("b", -3, shell);
    await vi.waitFor(() => expect(linkOf("dep1")?.classList.contains("keel-link-violated")).toBe(true));
    expect(shell.state.items.find((item) => item.id === "b")?.start_date).toBe("2026-12-05");
    // The core accepted the dates: a violation is shown, never refused.
    expect(commands(shell, "update_item")).toHaveLength(1);
    await userEvent.click(undo());
    await vi.waitFor(() => expect(linkOf("dep1")?.classList.contains("keel-link-violated")).toBe(false));
  });

  it("turns a violated link kept when the successor is moved past the day the predecessor is due", async () => {
    const { shell } = await chart();
    expect(linkOf("dep2")?.classList.contains("keel-link-violated")).toBe(true);
    // `c` starts on 4 December and `a` is due on the 5th: three days later is the 7th.
    await dragBar("c", 3, shell);
    await vi.waitFor(() => expect(linkOf("dep2")?.classList.contains("keel-link-violated")).toBe(false));
    expect(shell.state.items.find((item) => item.id === "c")?.start_date).toBe("2026-12-07");
    expect(getComputedStyle(arrowOf("dep2")).color).toBe(colorOf("var(--muted-foreground)"));
  });

  it("redraws the state of a link when a key moves the successor, from what the core answered", async () => {
    const { shell } = await chart();
    rowOf("c")?.focus();
    await userEvent.keyboard("{Alt>}{ArrowRight}{ArrowRight}{/Alt}");
    await vi.waitFor(() => expect(shell.state.items.find((item) => item.id === "c")?.start_date).toBe("2026-12-06"));
    await vi.waitFor(() => expect(linkOf("dep2")?.classList.contains("keel-link-violated")).toBe(false));
  });
});

/** A bar that is pressed and does not drag is a click, which opens the item's panel: closes it, if it did. */
async function closePanel(router: { state: { location: { search: { item?: string } } } }) {
  if (router.state.location.search.item === undefined) return;
  await page.getByRole("button", { name: "Close", exact: true }).click();
  await vi.waitFor(() => expect(router.state.location.search.item).toBeUndefined());
}

describe("the turn of an edit", () => {
  it("holds the turn of a link that was added until the dependencies are read again, so that no bar edit starts before its link is drawn", async () => {
    const { shell, router } = await chart();
    const release = hold(shell, "core_query:list_dependencies");
    dropLink("b", "d");
    await vi.waitFor(() => expect(commands(shell, "add_dependency")).toHaveLength(1));
    // The dependencies are being read: a drag of a bar does not start meanwhile.
    await vi.waitFor(() => expect(shell.callsOf("core_query:list_dependencies").length).toBeGreaterThanOrEqual(2));
    expect(takesDrag("d")).toBe(false);
    await dragBar("d", 3);
    await pause(150);
    expect(commands(shell, "update_item")).toEqual([]);
    release();
    await vi.waitFor(() => expect(linkIds()).toHaveLength(3));
    await closePanel(router);
    await vi.waitFor(() => expect(takesDrag("d")).toBe(true));
    await dragBar("d", 3, shell);
    await vi.waitFor(() => expect(commands(shell, "update_item")).toHaveLength(1));
  });

  it("holds the turn of a change of dates until the dependencies are read again, so that the link is drawn from the core's answer before the next edit", async () => {
    const { shell, router } = await chart();
    const release = hold(shell, "core_query:list_dependencies");
    await dragBar("b", -3, shell);
    await vi.waitFor(() => expect(commands(shell, "update_item")).toHaveLength(1));
    await vi.waitFor(() => expect(shell.callsOf("core_query:list_dependencies").length).toBeGreaterThanOrEqual(2));
    expect(takesDrag("d")).toBe(false);
    await dragBar("d", 3);
    await pause(150);
    expect(commands(shell, "update_item")).toHaveLength(1);
    release();
    await vi.waitFor(() => expect(linkOf("dep1")?.classList.contains("keel-link-violated")).toBe(true));
    await closePanel(router);
    await vi.waitFor(() => expect(takesDrag("d")).toBe(true));
    await dragBar("d", 3, shell);
    await vi.waitFor(() => expect(commands(shell, "update_item")).toHaveLength(2));
  });
});

describe("adding a link", () => {
  it("sends one AddDependency from the bar the link was dragged from to the bar it was dropped on, and draws the link once the core accepted it", async () => {
    const { shell, router } = await chart();
    const release = hold(shell, "core_execute:add_dependency");
    await dragLink("b", "d");
    await pause(100);
    expect(router.state.location.search.item ?? "none").toBe("none");
    await vi.waitFor(() => expect(commands(shell, "add_dependency")).toHaveLength(1));
    expect(commands(shell, "add_dependency")).toEqual([{ type: "add_dependency", from: "b", to: "d" }]);
    // The command is sent and not answered yet: nothing is drawn for it.
    await pause(100);
    expect(linkIds()).toEqual(["dep1", "dep2"]);
    release();
    await vi.waitFor(() => expect(linkIds()).toHaveLength(3));
    expect(commands(shell, "add_dependency")).toHaveLength(1);
    await expect.element(toast("Dependency added")).toBeInTheDocument();
    expect(announcer()).toBe("KEEL-4 waits for KEEL-2.");
    // The chart did not draw a link of its own: the one drawn is the dependency the core made.
    expect(linkIds().filter((id) => id !== "dep1" && id !== "dep2")).toEqual(["dep-0003"]);
  });

  it("takes the dependency back with Undo", async () => {
    const { shell } = await chart();
    dropLink("b", "d");
    await vi.waitFor(() => expect(linkIds()).toHaveLength(3));
    await userEvent.click(undo());
    await vi.waitFor(() => expect(linkIds()).toEqual(["dep1", "dep2"]));
    expect(commands(shell, "remove_dependency")).toEqual([{ type: "remove_dependency", from: "b", to: "d" }]);
  });

  it("shows the core's message for a dependency that would close a cycle and draws nothing", async () => {
    const { shell } = await chart();
    // `a` already leads to `b`: a link from `b` to `a` would close a cycle.
    dropLink("b", "a");
    await expect.element(toast("Could not add the dependency")).toBeInTheDocument();
    expect(document.body.textContent).toContain("would close a cycle");
    expect(commands(shell, "add_dependency")).toEqual([{ type: "add_dependency", from: "b", to: "a" }]);
    await pause(100);
    expect(linkIds()).toEqual(["dep1", "dep2"]);
    expect(announcer()).toContain("The dependency was not added. ");
    expect(announcer()).toContain("would close a cycle");
  });

  it("does not say that a dependency was not added when that cannot be told", async () => {
    const { shell } = await chart();
    shell.state.writeFails.set("core_execute:add_dependency", "unknown");
    dropLink("b", "d");
    await expect.element(toast("It is not known whether the change was made")).toBeInTheDocument();
    await vi.waitFor(() =>
      expect(announcer()).toContain("It is not known whether the dependency was added."),
    );
    expect(toast("Could not add the dependency").elements()).toHaveLength(0);
  });

  it("relies on the library not to offer a second link for a pair the chart draws a link between, which the next test covers from the core's side", async () => {
    await chart();
    // A drag that ends on a pair that has a link is not made into one: `addLink` is not called.
    expect(library.instance?.isLinkAllowed({ source: "a", target: "b", type: "0" } as never)).toBe(false);
    expect(library.instance?.isLinkAllowed({ source: "b", target: "d", type: "0" } as never)).toBe(true);
  });

  it("shows the core's message for a pair that has a dependency the chart has not heard of yet, and draws nothing more", async () => {
    const { shell } = await chart();
    // Another process added it, and the chart has not been told: the core is the one to refuse.
    shell.state.dependencies.push(dependency("dep9", "b", "d"));
    dropLink("b", "d");
    await expect.element(toast("Could not add the dependency")).toBeInTheDocument();
    expect(document.body.textContent).toContain("already has a dependency");
    expect(commands(shell, "add_dependency")).toEqual([{ type: "add_dependency", from: "b", to: "d" }]);
    expect(linkIds()).toEqual(["dep1", "dep2"]);
  });

  it("shows the message of a command that failed, whatever the reason, and draws nothing", async () => {
    const { shell } = await chart();
    shell.state.failNext.set(
      "core_execute:add_dependency",
      refuse({ kind: "validation", message: "invalid: the ends are in different projects (p1 and p2)" }),
    );
    dropLink("b", "d");
    await expect.element(toast("Could not add the dependency")).toBeInTheDocument();
    expect(document.body.textContent).toContain("the ends are in different projects");
    expect(linkIds()).toEqual(["dep1", "dep2"]);
    // The next try works: the refused one left no state behind.
    dropLink("b", "d");
    await vi.waitFor(() => expect(linkIds()).toHaveLength(3));
  });

  it("vetoes a link of another type than finish-to-start without a command, and draws nothing", async () => {
    const { shell } = await chart();
    // Start-to-start, finish-to-finish and start-to-finish, as the library adds them when a drag ends.
    for (const type of ["1", "2", "3"]) dropLink("b", "d", type);
    await pause(100);
    expect(commands(shell, "add_dependency")).toEqual([]);
    expect(linkIds()).toEqual(["dep1", "dep2"]);
    expect(library.instance?.getLinks().map((link) => String(link.id)).sort()).toEqual(["dep1", "dep2"]);
    expect(document.querySelector("[data-slot=toast-title]")).toBeNull();
    // A link of the right kind still works afterwards.
    dropLink("b", "d");
    await vi.waitFor(() => expect(commands(shell, "add_dependency")).toHaveLength(1));
  });

  it("sends a link dragged while a bar is being moved only once that move is answered", async () => {
    const { shell } = await chart();
    const release = hold(shell, "core_execute:update_item");
    rowOf("d")?.focus();
    await userEvent.keyboard("{Alt>}{ArrowRight}{/Alt}");
    await vi.waitFor(() => expect(commands(shell, "update_item")).toHaveLength(1));
    dropLink("b", "d");
    await pause(150);
    // The move holds the turn: the dependency waits for it.
    expect(commands(shell, "add_dependency")).toEqual([]);
    release();
    await vi.waitFor(() => expect(commands(shell, "add_dependency")).toEqual([{ type: "add_dependency", from: "b", to: "d" }]));
    await vi.waitFor(() => expect(linkIds()).toHaveLength(3));
    expect(commands(shell, "update_item")).toHaveLength(1);
    const order = shell.calls.filter((call) => call.command === "core_execute").map((call) => (call.payload as { command: { type: string } }).command.type);
    expect(order).toEqual(["update_item", "add_dependency"]);
  });

  it("opens no panel for a click on an end of a bar, which is where a link is dragged from, and still opens it for the bar", async () => {
    const { router } = await chart();
    const point = await pointOf("b", "end");
    await userEvent.click(point, { force: true } as never);
    await pause(150);
    expect(router.state.location.search.item).toBeUndefined();
    await userEvent.click(barOf("b") as HTMLElement);
    await vi.waitFor(() => expect(router.state.location.search).toMatchObject({ item: "b" }));
  });

  it("opens no panel when a press on a bar that does not drag comes up on one of the ends of that bar", async () => {
    const { shell, router } = await chart();
    // A bar edit is on its way, so a bar is not dragged meanwhile: the press and its release are only a click on the bar.
    const release = hold(shell, "core_execute:update_item");
    rowOf("d")?.focus();
    await userEvent.keyboard("{Alt>}{ArrowRight}{/Alt}");
    await vi.waitFor(() => expect(commands(shell, "update_item")).toHaveLength(1));
    const point = await pointOf("b", "end");
    await userEvent.dragAndDrop(barOf("b") as HTMLElement, point, { force: true } as never);
    await pause(150);
    expect(router.state.location.search.item).toBeUndefined();
    release();
  });

  it("starts no link drag in a read-only workspace: no end of a bar is a place to drag from", async () => {
    await chart({ readOnly: true });
    await userEvent.hover(barOf("b") as HTMLElement);
    await settle();
    expect(document.querySelectorAll(".gantt_link_control, .gantt_link_point")).toHaveLength(0);
    expect(linkIds()).toEqual(["dep1", "dep2"]);
  });

  it("sends nothing for a link that reaches the chart in a read-only workspace by another way, and says so", async () => {
    const { shell } = await chart({ readOnly: true });
    library.instance?.callEvent("onBeforeLinkAdd", ["new", { id: "new", source: "b", target: "d", type: "0" }]);
    await vi.waitFor(() => expect(announcer()).toBe("The dependency was not added: the workspace is read-only."));
    expect(commands(shell, "add_dependency")).toEqual([]);
    expect(linkIds()).toEqual(["dep1", "dep2"]);
  });

  it("does not draw the box of the library's own text for a drag, which would put the title of an item in the page unescaped", async () => {
    const shell = seed();
    seedLinks(shell);
    addItem(shell, { id: "x", title: "<img src=x onerror=alert(1)>", start: "2026-12-20", due: "2026-12-22" });
    await renderApp("/projects/p1/gantt");
    await untilDrawn(() => expect(rowIds()).toHaveLength(6));
    const hide = showEnds();
    const source = await pointOf("b", "end");
    const target = barOf("x") as HTMLElement;
    let text = "";
    const watcher = new MutationObserver(() => {
      text = document.querySelector(".gantt_link_tooltip")?.innerHTML ?? text;
    });
    watcher.observe(document.body, { subtree: true, childList: true });
    await userEvent.dragAndDrop(source, target, { targetPosition: { x: 4, y: 10 }, force: true } as never);
    watcher.disconnect();
    hide();
    expect(text).toContain("KEEL-2 finishes");
    expect(text).not.toContain("<img");
    expect(text).not.toContain("onerror");
  });
});

describe("removing a link", () => {
  it("does not say that a link stays when it cannot be told whether it was removed", async () => {
    const { shell } = await chart();
    shell.state.writeFails.set("core_execute:remove_dependency", "unknown");
    await select("dep1");
    await userEvent.keyboard("{Delete}");
    await vi.waitFor(() =>
      expect(announcer()).toContain("It is not known whether the dependency was removed."),
    );
    expect(toast("Could not remove the dependency").elements()).toHaveLength(0);
  });

  it("sends one RemoveDependency for the selected link on Delete, shows no dialog of the library and offers Undo", async () => {
    const { shell } = await chart();
    await select("dep1");
    expect(linkOf("dep1")?.getAttribute("aria-pressed")).toBe("true");
    expect(document.activeElement).toBe(linkOf("dep1"));
    await userEvent.keyboard("{Delete}");
    await vi.waitFor(() => expect(linkIds()).toEqual(["dep2"]));
    expect(commands(shell, "remove_dependency")).toEqual([{ type: "remove_dependency", from: "a", to: "b" }]);
    expect(document.querySelector(DHTMLX_DIALOGS)).toBeNull();
    await expect.element(toast("Dependency removed")).toBeInTheDocument();
    expect(document.body.textContent).toContain("KEEL-2 no longer waits for KEEL-1");
    await userEvent.click(undo());
    await vi.waitFor(() => expect(linkIds()).toEqual(["dep-0003", "dep2"].sort()));
    expect(commands(shell, "add_dependency")).toEqual([{ type: "add_dependency", from: "a", to: "b" }]);
    // The link is drawn as before: the dependency of the pair, in the same colour.
    expect(linkOf("dep-0003")?.classList.contains("keel-link-violated")).toBe(false);
  });

  it("sends nothing for Delete when no link is selected", async () => {
    const { shell } = await chart();
    rowOf("a")?.focus();
    await userEvent.keyboard("{Delete}");
    await settle();
    expect(commands(shell, "remove_dependency")).toEqual([]);
    expect(linkIds()).toEqual(["dep1", "dep2"]);
    expect(document.querySelector(DHTMLX_DIALOGS)).toBeNull();
  });

  it("ends the selection when the focus leaves the link, so that Delete then reaches nothing", async () => {
    const { shell } = await chart();
    await select("dep1");
    rowOf("a")?.focus();
    await vi.waitFor(() => expect(linkOf("dep1")?.classList.contains("keel-link-selected")).toBe(false));
    expect(linkOf("dep1")?.getAttribute("aria-pressed")).toBe("false");
    await userEvent.keyboard("{Delete}");
    await settle();
    expect(commands(shell, "remove_dependency")).toEqual([]);
  });

  it("keeps the link selected when the chart draws it again, so that Delete still reaches it", async () => {
    const { shell } = await chart();
    await select("dep1");
    // A dependency that another process added draws the links again.
    shell.state.dependencies.push(dependency("dep9", "b", "d"));
    await shell.emitChange([{ type: "dependency", id: "dep9" }]);
    await vi.waitFor(() => expect(linkIds()).toEqual(["dep1", "dep2", "dep9"]));
    await vi.waitFor(() => expect(document.activeElement).toBe(linkOf("dep1")));
    expect(linkOf("dep1")?.classList.contains("keel-link-selected")).toBe(true);
    await userEvent.keyboard("{Delete}");
    await vi.waitFor(() => expect(commands(shell, "remove_dependency")).toHaveLength(1));
  });

  it("removes the link from its context menu with one RemoveDependency, and closes the menu with Esc without a command", async () => {
    const { shell } = await chart();
    const open = (id: string) => {
      const box = arrowOf(id).getBoundingClientRect();
      arrowOf(id).dispatchEvent(
        new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: box.left + 4, clientY: box.top + 10 }),
      );
    };
    open("dep2");
    await expect.element(page.getByRole("menuitem", { name: "Remove dependency", exact: true })).toBeInTheDocument();
    expect(linkOf("dep2")?.classList.contains("keel-link-selected")).toBe(true);
    await userEvent.keyboard("{Escape}");
    await vi.waitFor(() => expect(document.querySelector("[data-slot=menu-popup]")).toBeNull());
    expect(commands(shell, "remove_dependency")).toEqual([]);

    open("dep2");
    await page.getByRole("menuitem", { name: "Remove dependency", exact: true }).click();
    await vi.waitFor(() => expect(linkIds()).toEqual(["dep1"]));
    expect(commands(shell, "remove_dependency")).toEqual([{ type: "remove_dependency", from: "a", to: "c" }]);
    expect(document.querySelector(DHTMLX_DIALOGS)).toBeNull();
    await expect.element(toast("Dependency removed")).toBeInTheDocument();
    await userEvent.click(undo());
    await vi.waitFor(() => expect(linkIds()).toHaveLength(2));
  });

  it("does not offer the browser's own menu on a link, and leaves the rest of the chart's right click alone", async () => {
    await chart();
    const onLink = new MouseEvent("contextmenu", { bubbles: true, cancelable: true });
    arrowOf("dep1").dispatchEvent(onLink);
    expect(onLink.defaultPrevented).toBe(true);
    const onBar = new MouseEvent("contextmenu", { bubbles: true, cancelable: true });
    (barOf("a") as HTMLElement).dispatchEvent(onBar);
    expect(onBar.defaultPrevented).toBe(false);
    await expect.element(page.getByRole("menuitem", { name: "Remove dependency", exact: true })).toBeInTheDocument();
  });

  it("does nothing on a double click on a link, which the library would offer to delete", async () => {
    const { shell, router } = await chart();
    await userEvent.dblClick(arrowOf("dep1"), { force: true } as never);
    await settle();
    expect(document.querySelector(DHTMLX_DIALOGS)).toBeNull();
    expect(commands(shell, "remove_dependency")).toEqual([]);
    expect(linkIds()).toEqual(["dep1", "dep2"]);
    expect(router.state.location.search.item).toBeUndefined();
    expect(shell.callsOf("core_execute")).toEqual([]);
  });

  it("opens no panel for a click on a link, which only selects it", async () => {
    const { router } = await chart();
    await select("dep1");
    expect(router.state.location.search.item).toBeUndefined();
  });

  it("shows the core's message for a removal that failed, and keeps the link", async () => {
    const { shell } = await chart();
    shell.state.failNext.set("core_execute:remove_dependency", refuse({ kind: "storage", message: "the index is unreadable" }));
    await select("dep1");
    await userEvent.keyboard("{Delete}");
    await expect.element(toast("Could not remove the dependency")).toBeInTheDocument();
    expect(document.body.textContent).toContain("the index is unreadable");
    expect(linkIds()).toEqual(["dep1", "dep2"]);
    expect(announcer()).toBe("The dependency was not removed. the index is unreadable");
  });

  it("removes nothing in a read-only workspace, where the menu item is disabled, and says so", async () => {
    const { shell } = await chart({ readOnly: true });
    await select("dep1");
    await userEvent.keyboard("{Delete}");
    await vi.waitFor(() => expect(announcer()).toBe("The dependency stays: the workspace is read-only."));
    expect(commands(shell, "remove_dependency")).toEqual([]);
    const box = arrowOf("dep2").getBoundingClientRect();
    arrowOf("dep2").dispatchEvent(
      new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: box.left + 4, clientY: box.top + 10 }),
    );
    const item = page.getByRole("menuitem", { name: "Remove dependency", exact: true });
    await expect.element(item).toBeInTheDocument();
    await expect.element(item).toHaveAttribute("aria-disabled", "true");
    expect(commands(shell, "remove_dependency")).toEqual([]);
    expect(linkIds()).toEqual(["dep1", "dep2"]);
  });

  it("tells a removal that came too late that the link is gone", async () => {
    const { shell } = await chart();
    await select("dep1");
    // The link is removed elsewhere, and the chart has not heard of it yet when Delete is pressed.
    const release = hold(shell, "core_query:list_dependencies");
    const row = shell.state.dependencies.find((entry) => entry.id === "dep1");
    if (row) row.tombstone = { deleted_at: shell.state.now, deleted_by: row.created_by };
    await shell.emitChange([{ type: "dependency", id: "dep1" }]);
    await userEvent.keyboard("{Delete}");
    await vi.waitFor(() => expect(commands(shell, "remove_dependency")).toHaveLength(1));
    release();
    await vi.waitFor(() => expect(linkIds()).toEqual(["dep2"]));
    // The core found no live dependency to remove, and the chart shows what it answered.
    expect(document.querySelector(DHTMLX_DIALOGS)).toBeNull();
  });
});

describe("a dependency asked for after an edit whose items could not be read", () => {
  it.each([
    {
      verb: "added",
      press: () => dropLink("b", "d"),
      sent: { type: "add_dependency", from: "b", to: "d" },
    },
    {
      verb: "removed",
      press: () => library.instance?.deleteLink("dep1"),
      sent: { type: "remove_dependency", from: "a", to: "b" },
    },
  ])("is $verb only once the chart is read again, and nothing is planned from the old days meanwhile", async ({ verb, press, sent }) => {
    const { shell } = await chart();
    const reads = failReads();
    reads.on();
    const before = barOf("d")?.style.left;
    rowOf("d")?.focus();
    await userEvent.keyboard("{Alt>}{ArrowRight}{/Alt}");
    await expect.element(page.getByRole("button", { name: "Retry", exact: true })).toBeInTheDocument();
    const moved = barOf("d")?.style.left;
    expect(moved).not.toBe(before);

    const why = "the chart could not be refreshed after the edit before. storage: the index is busy";
    press();
    await vi.waitFor(() => expect(announcer()).toBe(`The dependency was not ${verb}: ${why}`));
    await quiet();
    expect(commands(shell, sent.type)).toEqual([]);
    expect(barOf("d")?.style.left).toBe(moved);
    rowOf("d")?.focus();
    await userEvent.keyboard("{Alt>}{ArrowRight}{/Alt}");
    await vi.waitFor(() => expect(announcer()).toBe(`Docs was not moved: ${why}`));
    expect(commands(shell, "update_item")).toHaveLength(1);

    reads.off();
    press();
    await vi.waitFor(() => expect(commands(shell, sent.type)).toEqual([sent]));
    await quiet();
    expect(barOf("d")?.style.left).toBe(moved);
  });
});

describe("keeping the links current", () => {
  it("draws the dependency that another process added, and drops the one it removed, without a remount", async () => {
    const { shell } = await chart();
    const container = document.querySelector(".gantt_container");
    shell.state.dependencies.push(dependency("dep9", "b", "d"));
    await shell.emitChange([{ type: "dependency", id: "dep9" }]);
    await vi.waitFor(() => expect(linkIds()).toEqual(["dep1", "dep2", "dep9"]));
    const row = shell.state.dependencies.find((entry) => entry.id === "dep1");
    if (row) row.tombstone = { deleted_at: shell.state.now, deleted_by: row.created_by };
    await shell.emitChange([{ type: "dependency", id: "dep1" }]);
    await vi.waitFor(() => expect(linkIds()).toEqual(["dep2", "dep9"]));
    expect(document.querySelector(".gantt_container")).toBe(container);
  });

  it("follows the Dependencies section of the item panel: a dependency removed there leaves the chart", async () => {
    const { shell } = await chart({ path: "/projects/p1/gantt?item=c" });
    const container = document.querySelector(".gantt_container");
    await page.getByRole("button", { name: "Remove KEEL-1 from Depends on", exact: true }).click();
    await vi.waitFor(() => expect(linkIds()).toEqual(["dep1"]));
    expect(commands(shell, "remove_dependency")).toEqual([{ type: "remove_dependency", from: "a", to: "c" }]);
    expect(document.querySelector(".gantt_container")).toBe(container);
  });

  it("does not draw a link whose end is not on the chart: an end that has no dates, a deleted item or one a filter hides", async () => {
    const shell = seed();
    seedLinks(shell);
    // `u` has no dates and so no bar; `d` is filtered out below.
    shell.state.dependencies.push(dependency("dep3", "a", "u"), dependency("dep4", "b", "d"));
    (shell.state.items.find((item) => item.id === "d") as { status: string | null }).status = DOING;
    const filter = encodeURIComponent(JSON.stringify({ v: 1, all: [{ field: "status", is: ["s-todo"] }] }));
    await renderApp(`/projects/p1/gantt?filter=${filter}`);
    await untilDrawn(() => expect(rowIds()).toEqual(["a", "b", "c", "u"]));
    await vi.waitFor(() => expect(linkIds()).toEqual(["dep1", "dep2"]));
    // The link to the undated item and the one to the filtered item are not drawn; the dependencies are still the core's.
    expect(shell.state.dependencies.filter((entry) => !entry.tombstone)).toHaveLength(4);
  });

  it("drops the link of an item that was deleted, and draws it again when the item is restored", async () => {
    const shell = seed();
    seedLinks(shell);
    await renderApp("/projects/p1/gantt");
    await untilDrawn(() => expect(linkIds()).toEqual(["dep1", "dep2"]));
    const item = shell.state.items.find((candidate) => candidate.id === "b");
    if (!item) throw new Error("no item b");
    item.tombstone = { deleted_at: shell.state.now, deleted_by: "u1" };
    await shell.emitChange([{ type: "item", id: "b" }]);
    await vi.waitFor(() => expect(rowIds()).toEqual(["a", "c", "d", "u"]));
    await vi.waitFor(() => expect(linkIds()).toEqual(["dep2"]));
    item.tombstone = null;
    await shell.emitChange([{ type: "item", id: "b" }]);
    await vi.waitFor(() => expect(linkIds()).toEqual(["dep1", "dep2"]));
  });

  it("draws a link to an item that is not in view once its row is opened, and not while its parent is closed", async () => {
    const shell = seed();
    addItem(shell, { id: "e", kind: "epic", title: "Epic", start: "2026-12-01", due: "2026-12-20" });
    addItem(shell, { id: "k", title: "Kid", start: "2026-12-10", due: "2026-12-12", parent: "e" });
    addItem(shell, { id: "o", title: "Other", start: "2026-12-02", due: "2026-12-04" });
    shell.state.dependencies.push(dependency("dep1", "o", "k"));
    await renderApp("/projects/p1/gantt");
    await untilDrawn(() => expect(linkIds()).toEqual(["dep1"]));
    (document.querySelector(`.gantt_row[data-task-id="e"] .gantt_tree_icon`) as HTMLElement).click();
    await vi.waitFor(() => expect(linkIds()).toEqual([]));
    (document.querySelector(`.gantt_row[data-task-id="e"] .gantt_tree_icon`) as HTMLElement).click();
    await vi.waitFor(() => expect(linkIds()).toEqual(["dep1"]));
  });

  it("draws the chart once with its links, even when the dependencies are read after the items", async () => {
    const shell = seed();
    seedLinks(shell);
    const release = hold(shell, "core_query:list_dependencies");
    let drawn = 0;
    library.onInstance = (instance) => {
      const batch = instance.batchUpdate.bind(instance);
      vi.spyOn(instance, "batchUpdate").mockImplementation((work) => {
        drawn += 1;
        batch(work);
      });
    };
    const { client } = await renderApp("/projects/p1/gantt");
    // Every other read of the chart has been answered: the items and the project's statuses.
    const reads = () => client.getQueryCache().findAll({ predicate: (query) => queryType(query) !== "" && queryType(query) !== "list_dependencies" });
    await vi.waitFor(() => {
      expect(shell.callsOf("core_query:list_dependencies")).toHaveLength(1);
      expect(reads().map(queryType)).toEqual(expect.arrayContaining(["items", "get_project", "list_workflows"]));
      expect(reads().filter((query) => query.state.status !== "success" || query.state.fetchStatus !== "idle")).toEqual([]);
    });
    await settled();
    // The dependencies are the one read that is held: the chart is not drawn without them.
    const dependencies = client.getQueryCache().findAll({ predicate: (query) => queryType(query) === "list_dependencies" });
    expect(dependencies.map((query) => query.state.status)).toEqual(["pending"]);
    expect(drawn).toBe(0);
    expect(barOf("a")).toBeNull();
    release();
    await untilDrawn(() => expect(linkIds()).toEqual(["dep1", "dep2"]));
    await vi.waitFor(() => expect(client.isFetching()).toBe(0));
    await settled();
    expect(drawn).toBe(1);
  });

  it("draws the chart without links and says so when the dependencies cannot be read, and draws them after Try again", async () => {
    const shell = seed();
    seedLinks(shell);
    shell.state.failNext.set("core_query:list_dependencies", refuse({ kind: "storage", message: "the index is unreadable" }));
    await renderApp("/projects/p1/gantt");
    await untilDrawn(() => expect(rowIds()).toHaveLength(5));
    await expect.element(page.getByText("The dependencies could not be loaded", { exact: true })).toBeInTheDocument();
    expect(document.body.textContent).toContain("the index is unreadable");
    expect(linkIds()).toEqual([]);
    expect(barOf("a")).not.toBeNull();
    await page.getByRole("button", { name: "Try again", exact: true }).click();
    await vi.waitFor(() => expect(linkIds()).toEqual(["dep1", "dep2"]));
    await expect.element(page.getByText("The dependencies could not be loaded", { exact: true })).not.toBeInTheDocument();
  });

  it("keeps the links it had and says so when a later read of the dependencies fails", async () => {
    const { shell } = await chart();
    shell.state.failNext.set("core_query:list_dependencies", refuse({ kind: "storage", message: "the index is unreadable" }));
    shell.state.dependencies.push(dependency("dep9", "b", "d"));
    await shell.emitChange([{ type: "dependency", id: "dep9" }]);
    await expect.element(page.getByText("The dependencies could not be loaded", { exact: true })).toBeInTheDocument();
    expect(linkIds()).toEqual(["dep1", "dep2"]);
    await page.getByRole("button", { name: "Try again", exact: true }).click();
    await vi.waitFor(() => expect(linkIds()).toEqual(["dep1", "dep2", "dep9"]));
  });
});
