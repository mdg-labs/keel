import { clearMocks } from "@tauri-apps/api/mocks";
import type { GanttStatic } from "dhtmlx-gantt";
import ganttTypes from "dhtmlx-gantt/codebase/dhtmlxgantt.d.ts?raw";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import type { GanttItem } from "./data";
import type { GanttEdits } from "./edits";
import {
  type GanttHandle,
  mountGantt,
  NOT_CANCELABLE,
  NOT_EDITS,
  NOT_REACHABLE,
  ROUTED,
  VETOED_ALWAYS,
  VETOED_UNLESS_OURS,
} from "./mount";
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
  /** Every `onBefore…` property the package declares, by the interface that declares it. */
  function declaredByInterface(): Map<string, string[]> {
    const found = new Map<string, string[]>();
    for (const match of ganttTypes.matchAll(/^\s*"(onBefore\w+)"/gm)) {
      const header = ganttTypes.lastIndexOf("export interface ", match.index);
      const name = /export interface (\w+)/.exec(ganttTypes.slice(header, header + 80))?.[1] ?? "?";
      found.set(name, [...(found.get(name) ?? []), match[1] as string]);
    }
    return found;
  }

  /** The cancelable `onBefore…` events of the main interface: those whose handler answers with a boolean. */
  function declaredCancelable(): string[] {
    const start = ganttTypes.indexOf("export interface GanttEventCallback {");
    const body = ganttTypes.slice(start, ganttTypes.indexOf("\n}\n", start));
    return [...body.matchAll(/"(onBefore\w+)"\(([^;]*?)\):\s*([^;]+);/g)]
      .filter((match) => (match[3] as string).includes("boolean"))
      .map((match) => match[1] as string);
  }

  it("has every cancelable onBefore event vetoed, routed or named as one that changes no data", () => {
    const declared = declaredCancelable();
    expect(declared.length).toBeGreaterThanOrEqual(25);
    const known = new Set<string>([...VETOED_ALWAYS, ...ROUTED, ...VETOED_UNLESS_OURS, ...NOT_EDITS]);
    expect(declared.filter((name) => !known.has(name))).toEqual([]);
    // What the lists name is real: a name that the library does not declare is a mistake or a stale entry.
    const all = new Set(declared);
    const misnamed = [...VETOED_ALWAYS, ...ROUTED, ...VETOED_UNLESS_OURS, ...NOT_EDITS].filter(
      (name) => name.startsWith("onBefore") && !all.has(name) && !ganttTypes.includes(`"${name}"`),
    );
    expect(misnamed).toEqual([]);
  });

  it("names every onBefore property of the package: those of the main interface, and the reachable-by-nothing ones of the others", () => {
    const declared = declaredByInterface();
    const main = declared.get("GanttEventCallback") ?? [];
    const listed = new Set<string>([
      ...VETOED_ALWAYS,
      ...ROUTED,
      ...VETOED_UNLESS_OURS,
      ...NOT_EDITS,
      ...NOT_CANCELABLE,
    ]);
    expect(main.filter((name) => !listed.has(name))).toEqual([]);
    expect([...listed].filter((name) => name.startsWith("onBefore") && !main.includes(name))).toEqual([]);
    for (const [name, events] of declared) {
      if (name === "GanttEventCallback") continue;
      expect([name, [...events].sort()]).toEqual([name, [...(NOT_REACHABLE as Record<string, readonly string[]>)[name] ?? []].sort()]);
    }
    expect(Object.keys(NOT_REACHABLE).sort()).toEqual([...declared.keys()].filter((name) => name !== "GanttEventCallback").sort());
  });

  it("gives no column an inline editor, and keeps the other edit paths of the configuration closed", async () => {
    const mounted = mount();
    const { g } = mounted;
    expect(g.config.columns?.filter((column) => "editor" in column)).toEqual([]);
    expect(g.config).toMatchObject({
      drag_progress: false,
      drag_links: false,
      details_on_dblclick: false,
      details_on_create: false,
      order_branch: "marker",
      order_branch_free: true,
      show_progress: false,
      show_links: false,
    });
    mounted.box.remove();
  });
});

/** A chart in a box of its own, with three items, mounted as the view mounts it. */
function mount(edits?: GanttEdits): { handle: GanttHandle; g: GanttStatic; box: HTMLElement; items: GanttItem[] } {
  const box = document.createElement("div");
  box.style.cssText = "width: 900px; height: 400px; position: fixed; top: 0; left: 0; background: white";
  document.body.append(box);
  const handle = mountGantt(box, { paneWidth: 900, scale: "day", onOpen: () => {}, edits });
  const item = (id: string, over: Partial<GanttItem>): GanttItem => ({
    id,
    parent: null,
    home: "p1",
    kind: "task",
    key: `KEEL-${id}`,
    title: id,
    start: null,
    due: null,
    category: "todo",
    overdue: false,
    ...over,
  });
  const items = [
    item("a", { start: "2026-12-14", due: "2026-12-16" }),
    item("b", { start: "2026-12-18", due: "2026-12-21" }),
    item("c", {}),
  ];
  handle.sync(items, "2026-12-16");
  return { handle, g: handle.instance, box, items };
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
  it("has no progress knob and no link handle on a bar, and is unchanged by double clicks, Delete and Enter", async () => {
    const shell = seed();
    seedOutline(shell);
    const { router } = await renderApp("/projects/p1/gantt");
    await vi.waitFor(() => expect(rowIds()).toHaveLength(6));
    const before = chartState();
    // The handles of a move and a resize are drawn; the knob of the progress and the ends links are made from are not.
    expect(document.querySelectorAll(".gantt_task_drag").length).toBeGreaterThan(0);
    expect(document.querySelectorAll(".gantt_task_progress_drag, .gantt_link_control, .gantt_link_point")).toHaveLength(0);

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

/** Edits that write down what they are asked, and answer with `preview` (none by default). */
function stubEdits(options: { allowed?: boolean; preview?: readonly GanttItem[] | null } = {}) {
  const asked: unknown[] = [];
  const edits: GanttEdits = {
    allowed: () => options.allowed ?? true,
    dates: (id, drag) => {
      asked.push(["dates", id, drag]);
      return options.preview ?? null;
    },
    move: (id, drop) => {
      asked.push(["move", id, drop]);
      return options.preview ?? null;
    },
    key: (key, id) => {
      asked.push(["key", key, id]);
    },
  };
  return { edits, asked };
}

const microtask = () => new Promise<void>((resolve) => queueMicrotask(resolve));

describe("the events that route an edit", () => {
  let mounted: ReturnType<typeof mount> | null = null;
  afterEach(() => {
    mounted?.box.remove();
    mounted = null;
  });

  it("let a drag of a bar start only for a move or a resize of an item that is drawn, while an edit may start", () => {
    let open = true;
    const stub = stubEdits();
    stub.edits.allowed = () => open;
    mounted = mount(stub.edits);
    const { g, handle } = mounted;
    const start = (id: string, mode: string) => g.callEvent("onBeforeTaskDrag", [id, mode, {}]);
    // The chart is read-only until the view says the workspace can be written to.
    expect(start("a", "move")).toBe(false);
    handle.setEditable(true);
    expect(start("a", "move")).toBe(true);
    expect(start("a", "resize")).toBe(true);
    expect(start("a", "progress")).toBe(false);
    expect(start("a", "ignore")).toBe(false);
    expect(start("gone", "move")).toBe(false);
    open = false;
    expect(start("a", "move")).toBe(false);
    open = true;
    handle.setEditable(false);
    expect(start("a", "move")).toBe(false);
    expect(g.config.readonly).toBe(true);
  });

  it("start no drag when the chart was given no edits", () => {
    mounted = mount();
    mounted.handle.setEditable(true);
    expect(mounted.g.callEvent("onBeforeTaskDrag", ["a", "move", {}])).toBe(false);
    expect(mounted.g.callEvent("onRowDragStart", ["a", null, null])).toBe(false);
  });

  it("send the drop of a bar as the days it moved or the end that was put on a day, and always veto the change of the dates", async () => {
    const stub = stubEdits();
    mounted = mount(stub.edits);
    const { g, handle } = mounted;
    handle.setEditable(true);
    const drop = (mode: string, change: Partial<{ start_date: Date; end_date: Date }>) => {
      const task = g.getTask("a") as unknown as { start_date: Date; end_date: Date };
      const original = g.copy(g.getTask("a"));
      Object.assign(task, change);
      const answer = g.callEvent("onBeforeTaskChanged", ["a", mode, original]);
      Object.assign(task, { start_date: original.start_date, end_date: original.end_date });
      return answer;
    };
    // Bar "a" covers 14 to 16 December: from the 14th at midnight to the 17th at midnight.
    const later = { start_date: new Date(2026, 11, 17), end_date: new Date(2026, 11, 20) };
    expect(drop("move", later)).toBe(false);
    expect(drop("move", { start_date: new Date(2026, 11, 12), end_date: new Date(2026, 11, 15) })).toBe(false);
    expect(drop("resize", { start_date: new Date(2026, 11, 11) })).toBe(false);
    expect(drop("resize", { end_date: new Date(2026, 11, 20) })).toBe(false);
    // A drop on the place it was lifted from and a progress drag send nothing.
    expect(drop("move", {})).toBe(false);
    expect(drop("progress", later)).toBe(false);
    expect(stub.asked).toEqual([
      ["dates", "a", { mode: "move", days: 3 }],
      ["dates", "a", { mode: "move", days: -2 }],
      ["dates", "a", { mode: "resize", edge: "left", day: "2026-12-11" }],
      ["dates", "a", { mode: "resize", edge: "right", day: "2026-12-19" }],
    ]);
    await microtask();
  });

  it("send the drop of a row as its new parent and the rows above it, and always veto the move", async () => {
    const stub = stubEdits();
    mounted = mount(stub.edits);
    const { g, handle } = mounted;
    handle.setEditable(true);
    // Rows a, b, c are the top of the outline; the index counts the children without the dragged row.
    expect(g.callEvent("onBeforeRowDragEnd", ["c", 0, 1])).toBe(false);
    expect(g.callEvent("onBeforeRowDragEnd", ["c", 0, 0])).toBe(false);
    expect(g.callEvent("onBeforeRowDragEnd", ["a", 0, 2])).toBe(false);
    expect(g.callEvent("onBeforeRowDragEnd", ["c", "b", 0])).toBe(false);
    expect(stub.asked).toEqual([
      ["move", "c", { parent: null, above: ["a"] }],
      ["move", "c", { parent: null, above: [] }],
      ["move", "a", { parent: null, above: ["b", "c"] }],
      ["move", "c", { parent: "b", above: [] }],
    ]);
    await microtask();
  });

  it("let a drag of a row start while an edit may, and let its marker move", async () => {
    let open = true;
    const stub = stubEdits();
    stub.edits.allowed = () => open;
    mounted = mount(stub.edits);
    const { g, handle } = mounted;
    expect(g.callEvent("onRowDragStart", ["a", null, null])).toBe(false);
    handle.setEditable(true);
    expect(g.callEvent("onRowDragStart", ["a", null, null])).toBe(true);
    expect(g.callEvent("onBeforeRowDragMove", ["a", 0, 1])).toBe(true);
    g.callEvent("onBeforeRowDragEnd", ["a", 0, 0]);
    open = false;
    expect(g.callEvent("onRowDragStart", ["a", null, null])).toBe(false);
    await microtask();
  });

  it("show what the drop asked for after the veto, before a frame is drawn", async () => {
    const preview: GanttItem[] = [];
    const stub = stubEdits({ preview });
    mounted = mount(stub.edits);
    const { g, handle, items } = mounted;
    preview.push({ ...(items[0] as GanttItem), start: "2026-12-17", due: "2026-12-19" }, ...items.slice(1));
    handle.setEditable(true);
    g.callEvent("onTaskDragStart", []);
    const task = g.getTask("a") as unknown as { start_date: Date; end_date: Date };
    const original = g.copy(g.getTask("a"));
    Object.assign(task, { start_date: new Date(2026, 11, 17), end_date: new Date(2026, 11, 20) });
    expect(g.callEvent("onBeforeTaskChanged", ["a", "move", original])).toBe(false);
    // The library puts the dates it lifted the bar from back, as it does after a veto.
    Object.assign(task, { start_date: original.start_date, end_date: original.end_date });
    expect(g.getTask("a").start_date).toEqual(new Date(2026, 11, 14));
    await microtask();
    expect(g.getTask("a").start_date).toEqual(new Date(2026, 11, 17));
    expect(g.getTask("a").end_date).toEqual(new Date(2026, 11, 20));
  });

  it("keep what is read from the core while a bar is dragged until the drop, and show it then", async () => {
    const stub = stubEdits();
    mounted = mount(stub.edits);
    const { g, handle, items } = mounted;
    handle.setEditable(true);
    g.callEvent("onTaskDragStart", []);
    const later = items.map((item) => (item.id === "b" ? { ...item, start: "2026-12-22", due: "2026-12-24" } : item));
    handle.sync(later, "2026-12-16");
    // A drag is not drawn over: the chart waits.
    expect(g.getTask("b").start_date).toEqual(new Date(2026, 11, 18));
    g.callEvent("onBeforeTaskChanged", ["a", "move", g.copy(g.getTask("a"))]);
    await microtask();
    expect(g.getTask("b").start_date).toEqual(new Date(2026, 11, 22));
    // The drag is over: what is read from the core now is drawn at once.
    handle.sync(items, "2026-12-16");
    expect(g.getTask("b").start_date).toEqual(new Date(2026, 11, 18));
  });

  it("keep what is read from the core while a row is dragged until the drop, and show it then", async () => {
    const stub = stubEdits();
    mounted = mount(stub.edits);
    const { g, handle, items } = mounted;
    handle.setEditable(true);
    expect(g.callEvent("onRowDragStart", ["a", null, null])).toBe(true);
    const later = items.map((item) => (item.id === "b" ? { ...item, title: "Renamed" } : item));
    handle.sync(later, "2026-12-16");
    expect(g.getTask("b").text).toBe("b");
    g.callEvent("onBeforeRowDragEnd", ["a", 0, 0]);
    await microtask();
    expect(g.getTask("b").text).toBe("Renamed");
  });
});
