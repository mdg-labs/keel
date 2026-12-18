import { clearMocks } from "@tauri-apps/api/mocks";
import type { GanttStatic } from "dhtmlx-gantt";
import ganttTypes from "dhtmlx-gantt/codebase/dhtmlxgantt.d.ts?raw";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import type { GanttItem } from "./data";
import { type GanttHandle, mountGantt, NOT_EDITS, VETOED_ALWAYS, VETOED_UNLESS_OURS } from "./mount";
import {
  barOf,
  chartState,
  DHTMLX_DIALOGS,
  NOW,
  resetKeys,
  rowIds,
  rowOf,
  seed,
  seedOutline,
} from "./test-support";

beforeEach(async () => {
  resetKeys();
  await page.viewport(1280, 800);
  vi.useFakeTimers({ now: NOW, toFake: ["Date"] });
  installMatchMedia(false);
  window.localStorage.clear();
});

afterEach(async () => {
  await cleanup();
  clearMocks();
  vi.useRealTimers();
  vi.restoreAllMocks();
  window.localStorage.clear();
});

const settle = () => new Promise<void>((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve())));

describe("the edit paths of DHTMLX Gantt 10.1.1", () => {
  /** The cancelable `onBefore…` events the library declares: those whose handler answers with a boolean. */
  function declaredCancelable(): string[] {
    const start = ganttTypes.indexOf("export interface GanttEventCallback {");
    const body = ganttTypes.slice(start, ganttTypes.indexOf("\n}\n", start));
    return [...body.matchAll(/"(onBefore\w+)"\(([^;]*?)\):\s*([^;]+);/g)]
      .filter((match) => (match[3] as string).includes("boolean"))
      .map((match) => match[1] as string);
  }

  it("has every cancelable onBefore event either vetoed or named as one that changes no data", () => {
    const declared = declaredCancelable();
    expect(declared.length).toBeGreaterThanOrEqual(25);
    const known = new Set<string>([...VETOED_ALWAYS, ...VETOED_UNLESS_OURS, ...NOT_EDITS]);
    expect(declared.filter((name) => !known.has(name))).toEqual([]);
    // What the lists name is real: a name that the library does not declare is a mistake or a stale entry.
    const all = new Set(declared);
    const misnamed = [...VETOED_ALWAYS, ...VETOED_UNLESS_OURS, ...NOT_EDITS].filter(
      (name) => name.startsWith("onBefore") && !all.has(name) && !ganttTypes.includes(`"${name}"`),
    );
    expect(misnamed).toEqual([]);
  });
});

/** A chart in a box of its own, with three items, mounted as the view mounts it. */
function mount(): { handle: GanttHandle; g: GanttStatic; box: HTMLElement } {
  const box = document.createElement("div");
  box.style.cssText = "width: 900px; height: 400px; position: fixed; top: 0; left: 0; background: white";
  document.body.append(box);
  const handle = mountGantt(box, { paneWidth: 900, scale: "day", onOpen: () => {} });
  const item = (id: string, over: Partial<GanttItem>): GanttItem => ({
    id,
    parent: null,
    kind: "task",
    key: `KEEL-${id}`,
    title: id,
    start: null,
    due: null,
    category: "todo",
    overdue: false,
    ...over,
  });
  handle.sync(
    [
      item("a", { start: "2026-12-14", due: "2026-12-16" }),
      item("b", { start: "2026-12-18", due: "2026-12-21" }),
      item("c", {}),
    ],
    "2026-12-16",
  );
  return { handle, g: handle.instance, box };
}

/** Where every task and link of a chart is, as text. */
function dataOf(g: GanttStatic): string {
  const tasks: string[] = [];
  g.eachTask((task) =>
    tasks.push(`${task.id}|${task.parent}|${task.text}|${task.start_date?.toISOString()}|${task.end_date?.toISOString()}|${task.progress}`),
  );
  return [...tasks, ...g.getLinks().map((link) => `link ${link.id} ${link.source}>${link.target}`)].join("\n");
}

describe("the events that veto an edit, alone", () => {
  let box: HTMLElement | null = null;
  afterEach(() => {
    box?.remove();
    box = null;
  });

  it("answer false for every edit, whatever the configuration allows", () => {
    const mounted = mount();
    box = mounted.box;
    const { g } = mounted;
    for (const name of VETOED_ALWAYS) {
      const clicked = name === "onLinkDblClick" || name === "onTaskDblClick";
      expect(g.callEvent(name, clicked ? ["a", new MouseEvent("dblclick")] : ["a", "move", {}]), name).toBe(false);
    }
    // Only a write of the view itself passes: DHTMLX's own writes outside it do not.
    const before = dataOf(g);
    const added = g.addTask({ id: "x", text: "x", start_date: new Date(2026, 11, 1), duration: 2 } as never);
    g.updateTask("a", { ...g.getTask("a"), text: "changed" });
    g.moveTask("b", 0, "a");
    g.deleteTask("b");
    expect(added).toBeDefined();
    expect(dataOf(g)).toBe(before);
    expect(g.isTaskExists("x")).toBe(false);
    expect(g.addLink({ id: 1, source: "a", target: "b", type: "0" })).not.toBe(1);
    expect(g.getLinks()).toEqual([]);
  });

  it("hold a drag, a resize, a progress drag, a link drag and a double click when the configuration allows them", async () => {
    const mounted = mount();
    box = mounted.box;
    const { g } = mounted;
    g.config.readonly = false;
    g.config.drag_move = true;
    g.config.drag_resize = true;
    g.config.drag_progress = true;
    g.config.drag_links = true;
    g.config.order_branch = true;
    g.config.details_on_dblclick = true;
    g.config.show_links = true;
    g.render();
    await vi.waitFor(() => expect(barOf("a")).not.toBeNull());
    const before = dataOf(g);
    const bar = barOf("a") as HTMLElement;
    const other = barOf("b") as HTMLElement;

    await userEvent.dragAndDrop(bar, other);
    await userEvent.dragAndDrop(bar, box as HTMLElement, { sourcePosition: { x: 2, y: 10 }, targetPosition: { x: 400, y: 300 } } as never);
    await userEvent.dragAndDrop(bar, box as HTMLElement, { sourcePosition: { x: 40, y: 20 }, targetPosition: { x: 300, y: 300 } } as never);
    const HANDLES = ".gantt_task_drag, .gantt_link_control div, .gantt_task_progress_drag";
    let dragged = 0;
    for (let index = 0; index < 5; index += 1) {
      // The handles of a bar are there while the pointer is over it.
      await userEvent.hover(barOf("a") as HTMLElement);
      const handle = [...document.querySelectorAll<HTMLElement>(HANDLES)].filter(
        (candidate) => candidate.getBoundingClientRect().width > 0,
      )[index];
      if (!handle) continue;
      await userEvent.dragAndDrop(handle, barOf("b") as HTMLElement);
      dragged += 1;
    }
    expect(dragged).toBeGreaterThan(0);
    const row = rowOf("a");
    if (row) await userEvent.dragAndDrop(row, rowOf("b") as HTMLElement);
    await userEvent.dblClick(barOf("a") as HTMLElement);
    await settle();
    expect(document.querySelector(DHTMLX_DIALOGS)).toBeNull();
    expect(dataOf(g)).toBe(before);
  });

  it("hold a double click on a link, which DHTMLX would offer to delete", async () => {
    const mounted = mount();
    box = mounted.box;
    const { g } = mounted;
    g.config.readonly = false;
    g.config.show_links = true;
    // A link read as data, which does not pass the events of an edit.
    g.parse({ data: [], links: [{ id: 7, source: "a", target: "b", type: "0" }] } as never);
    g.render();
    await vi.waitFor(() => expect(document.querySelector(".gantt_task_link")).not.toBeNull());
    expect(g.getLinks()).toHaveLength(1);
    const link = [...document.querySelectorAll<HTMLElement>(".gantt_task_link .gantt_line_wrapper div, .gantt_task_link div")].find(
      (part) => part.getBoundingClientRect().width > 0 && part.getBoundingClientRect().height > 0,
    );
    expect(link).toBeDefined();
    await userEvent.dblClick(link as HTMLElement);
    await settle();
    expect(document.querySelector(DHTMLX_DIALOGS)).toBeNull();
    expect(g.getLinks()).toHaveLength(1);
  });

  it("hold Delete and Enter on a focused row, which DHTMLX's keyboard navigation would turn into a confirm and a form", async () => {
    const mounted = mount();
    box = mounted.box;
    const { g } = mounted;
    g.config.readonly = false;
    await vi.waitFor(() => expect(rowOf("a")).not.toBeNull());
    const before = dataOf(g);
    rowOf("a")?.focus();
    await userEvent.keyboard("{Delete}");
    await userEvent.keyboard("{Enter}");
    await settle();
    expect(document.querySelector(DHTMLX_DIALOGS)).toBeNull();
    expect(dataOf(g)).toBe(before);
  });
});

describe("the chart as shipped, driven with the mouse and the keyboard", () => {
  it("is unchanged, in the chart and the document, by a drag, a resize, a progress drag, a link drag, double clicks, Delete and Enter", async () => {
    const shell = seed();
    seedOutline(shell);
    const { router } = await renderApp("/projects/p1/gantt");
    await vi.waitFor(() => expect(rowIds()).toHaveLength(6));
    const before = chartState();
    const bar = barOf("t1") as HTMLElement;
    const other = barOf("t2") as HTMLElement;
    const timeline = document.querySelector(".gantt_task_bg") as HTMLElement;
    const box = bar.getBoundingClientRect();
    const place = (x: number, y: number) => ({ x: x - timeline.getBoundingClientRect().left, y: y - timeline.getBoundingClientRect().top });

    await userEvent.dragAndDrop(bar, timeline, {
      sourcePosition: { x: box.width / 2, y: box.height / 2 },
      targetPosition: place(box.left + box.width / 2 + 120, box.top + box.height / 2),
    } as never);
    await userEvent.dragAndDrop(bar, timeline, {
      sourcePosition: { x: box.width - 2, y: box.height / 2 },
      targetPosition: place(box.right + 90, box.top + box.height / 2),
    } as never);
    await userEvent.dragAndDrop(bar, timeline, {
      sourcePosition: { x: 2, y: box.height / 2 },
      targetPosition: place(box.left - 40, box.top + box.height / 2),
    } as never);
    await userEvent.dragAndDrop(bar, timeline, {
      sourcePosition: { x: box.width / 2, y: box.height - 2 },
      targetPosition: place(box.left + box.width / 2 + 60, box.top + box.height - 2),
    } as never);
    await userEvent.dragAndDrop(bar, other, { sourcePosition: { x: box.width - 1, y: box.height / 2 } } as never);
    await settle();
    expect(chartState()).toBe(before);
    expect(document.querySelector(DHTMLX_DIALOGS)).toBeNull();
    expect(shell.callsOf("core_execute")).toEqual([]);

    rowOf("t1")?.focus();
    await userEvent.keyboard("{Delete}");
    await settle();
    expect(chartState()).toBe(before);
    expect(router.state.location.search.item).toBeUndefined();
    expect(document.querySelector(DHTMLX_DIALOGS)).toBeNull();

    // The first click of a double click opens the panel and the second lands on its backdrop.
    await userEvent.dblClick(barOf("t2") as HTMLElement);
    await settle();
    expect(document.querySelector(DHTMLX_DIALOGS)).toBeNull();
    expect(chartState().replace(/gantt_selected/g, "")).toBe(before);
    rowOf("t1")?.focus();
    await userEvent.keyboard("{Enter}");
    await vi.waitFor(() => expect(router.state.location.search).toMatchObject({ item: "t1" }));
    await settle();
    expect(document.querySelector(DHTMLX_DIALOGS)).toBeNull();
    expect(chartState().replace(/gantt_selected/g, "")).toBe(before);
    expect(shell.callsOf("core_execute")).toEqual([]);
  });
});
