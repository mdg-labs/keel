import { clearMocks } from "@tauri-apps/api/mocks";
import type { GanttStatic } from "dhtmlx-gantt";
import ganttTypes from "dhtmlx-gantt/codebase/dhtmlxgantt.d.ts?raw";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { setViewport } from "@/test/viewport";
import type { GanttItem } from "./data";
import type { GanttEdits } from "./edits";
import type { GanttLink } from "./links";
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
  chartSettled,
  untilDrawn,
} from "./test-support";

beforeEach(async () => {
  resetKeys();
  await setViewport(1280, 800);
  vi.useFakeTimers({ now: NOW, toFake: ["Date"] });
  installMatchMedia(false);
  window.localStorage.clear();
});

/** Every chart `mount` made, destroyed after each test whether or not it passed. */
const mountedCharts: Array<{ handle: GanttHandle; box: HTMLElement }> = [];

afterEach(async () => {
  for (const { handle, box } of mountedCharts.splice(0)) {
    try {
      handle.destroy();
    } finally {
      box.remove();
    }
  }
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
      drag_links: true,
      details_on_dblclick: false,
      details_on_create: false,
      order_branch: "marker",
      order_branch_free: true,
      show_progress: false,
      show_links: true,
    });
  });
});

/** A chart in a box of its own, with three items, mounted as the view mounts it. */
function mount(edits?: GanttEdits): { handle: GanttHandle; g: GanttStatic; box: HTMLElement; items: GanttItem[] } {
  const box = document.createElement("div");
  box.style.cssText = "width: 900px; height: 400px; position: fixed; top: 0; left: 0; background: white";
  document.body.append(box);
  let handle: GanttHandle;
  try {
    handle = mountGantt(box, { paneWidth: 900, scale: "day", onOpen: () => {}, edits });
  } catch (error) {
    box.remove();
    throw error;
  }
  mountedCharts.push({ handle, box });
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
    violations: [],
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
  it("answer false for every edit, whatever the configuration allows", () => {
    const mounted = mount();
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

  /** A chart whose configuration allows every edit, with what it holds as it was drawn. */
  async function openedChart() {
    const mounted = mount();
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
    await untilDrawn(() => expect(barOf("a")).not.toBeNull());
    return { g, chart: mounted.box, before: dataOf(g) };
  }

  /** The bar of `id` once nothing is left that would replace it. */
  async function settledBar(id: string) {
    await chartSettled();
    return barOf(id) as HTMLElement;
  }

  it("hold a drag of a bar when the configuration allows it", async () => {
    const { g, chart, before } = await openedChart();

    await userEvent.dragAndDrop(await settledBar("a"), barOf("b") as HTMLElement);
    await userEvent.dragAndDrop(await settledBar("a"), chart, { sourcePosition: { x: 2, y: 10 }, targetPosition: { x: 400, y: 300 } } as never);
    await userEvent.dragAndDrop(await settledBar("a"), chart, { sourcePosition: { x: 40, y: 20 }, targetPosition: { x: 300, y: 300 } } as never);
    await settle();
    expect(document.querySelector(DHTMLX_DIALOGS)).toBeNull();
    expect(dataOf(g)).toBe(before);
  });

  it("hold a resize, a progress drag and a link drag when the configuration allows them", async () => {
    const { g, before } = await openedChart();
    const HANDLES = ".gantt_task_drag, .gantt_link_control div, .gantt_task_progress_drag";
    let dragged = 0;
    for (let index = 0; index < 5; index += 1) {
      // The handles of a bar are there while the pointer is over it.
      await userEvent.hover(await settledBar("a"));
      const handle = [...document.querySelectorAll<HTMLElement>(HANDLES)].filter(
        (candidate) => candidate.getBoundingClientRect().width > 0,
      )[index];
      if (!handle) continue;
      await userEvent.dragAndDrop(handle, barOf("b") as HTMLElement);
      dragged += 1;
    }
    expect(dragged).toBeGreaterThan(0);
    await settle();
    expect(document.querySelector(DHTMLX_DIALOGS)).toBeNull();
    expect(dataOf(g)).toBe(before);
  });

  it("hold a drag of a row and a double click when the configuration allows them", async () => {
    const { g, before } = await openedChart();
    await chartSettled();
    const row = rowOf("a");
    if (row) await userEvent.dragAndDrop(row, rowOf("b") as HTMLElement);
    await userEvent.dblClick(await settledBar("a"));
    await settle();
    expect(document.querySelector(DHTMLX_DIALOGS)).toBeNull();
    expect(dataOf(g)).toBe(before);
  });

  it("hold a double click on a link, which DHTMLX would offer to delete", async () => {
    const mounted = mount();
    const { g } = mounted;
    g.config.readonly = false;
    g.config.show_links = true;
    // A link read as data, which does not pass the events of an edit.
    g.parse({ data: [], links: [{ id: 7, source: "a", target: "b", type: "0" }] } as never);
    g.render();
    await untilDrawn(() => expect(document.querySelector(".gantt_task_link")).not.toBeNull());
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
  it("has no progress knob on a bar, and is unchanged by double clicks, Delete and Enter", async () => {
    const shell = seed();
    seedOutline(shell);
    const { router } = await renderApp("/projects/p1/gantt");
    await untilDrawn(() => expect(rowIds()).toHaveLength(6));
    const before = chartState();
    // The handles of a move and a resize and the ends links are made from are drawn; the knob of the progress is not.
    expect(document.querySelectorAll(".gantt_task_drag").length).toBeGreaterThan(0);
    expect(document.querySelectorAll(".gantt_link_point").length).toBeGreaterThan(0);
    expect(document.querySelectorAll(".gantt_task_progress_drag")).toHaveLength(0);

    rowOf("t1")?.focus();
    await userEvent.keyboard("{Delete}");
    await settle();
    expect(chartState()).toBe(before);
    expect(router.state.location.search.item).toBeUndefined();
    expect(document.querySelector(DHTMLX_DIALOGS)).toBeNull();

    // The first click of a double click opens the panel and the second lands on its backdrop.
    await chartSettled();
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
    addLink: (from, to) => {
      asked.push(["add-link", from, to]);
    },
    removeLink: (id) => {
      asked.push(["remove-link", id]);
    },
  };
  return { edits, asked };
}

const microtask = () => new Promise<void>((resolve) => queueMicrotask(resolve));

describe("the events that route an edit", () => {
  let mounted: ReturnType<typeof mount> | null = null;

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

  /** A link of the chart, from `a` to `b` unless said otherwise. */
  const link = (id: string, over: Partial<GanttLink> = {}): GanttLink => ({
    id,
    from: "a",
    to: "b",
    fromKey: "KEEL-a",
    toKey: "KEEL-b",
    violated: false,
    ...over,
  });
  const linkIdsOf = (g: GanttStatic) => g.getLinks().map((entry) => String(entry.id));

  it("send a link dragged from one bar to another as a dependency of those two items, only for finish-to-start, and always veto the library's own link", () => {
    const stub = stubEdits();
    mounted = mount(stub.edits);
    const { g, handle } = mounted;
    handle.setEditable(true);
    const add = (type: string, source = "a", target = "b") =>
      g.callEvent("onBeforeLinkAdd", ["new", { id: "new", source, target, type }]);
    expect(add("0")).toBe(false);
    expect(add("0", "b", "a")).toBe(false);
    // Start-to-start, finish-to-finish and start-to-finish are not Keel's: vetoed, nothing asked.
    expect(add("1")).toBe(false);
    expect(add("2")).toBe(false);
    expect(add("3")).toBe(false);
    expect(stub.asked).toEqual([
      ["add-link", "a", "b"],
      ["add-link", "b", "a"],
    ]);
    expect(g.getLinks()).toEqual([]);
    // The library's own write of a link outside the view is vetoed too, and asks nothing.
    expect(g.addLink({ id: "own", source: "a", target: "b", type: "0" })).not.toBe("own");
    expect(g.getLinks()).toEqual([]);
    expect(stub.asked).toHaveLength(3);
  });

  it("veto every link event, and ask for nothing, when the chart was given no edits", () => {
    mounted = mount();
    const { g, handle } = mounted;
    handle.setEditable(true);
    handle.sync(mounted.items, "2026-12-16", [link("d1")]);
    expect(g.callEvent("onBeforeLinkAdd", ["new", { id: "new", source: "a", target: "b", type: "0" }])).toBe(false);
    expect(g.callEvent("onBeforeLinkDelete", ["d1", g.getLink("d1")])).toBe(false);
    expect(g.callEvent("onBeforeLinkUpdate", ["d1", g.getLink("d1")])).toBe(false);
    expect(linkIdsOf(g)).toEqual(["d1"]);
  });

  it("send the removal of a link that is drawn as the dependency's ID, and always veto the library's own removal", () => {
    const stub = stubEdits();
    mounted = mount(stub.edits);
    const { g, handle, items } = mounted;
    handle.setEditable(true);
    handle.sync(items, "2026-12-16", [link("d1")]);
    expect(linkIdsOf(g)).toEqual(["d1"]);
    expect(g.callEvent("onBeforeLinkDelete", ["d1", g.getLink("d1")])).toBe(false);
    // Deleting through the library's method is the same event, vetoed and sent.
    g.deleteLink("d1");
    expect(linkIdsOf(g)).toEqual(["d1"]);
    // A link that is not on the chart asks for nothing.
    expect(g.callEvent("onBeforeLinkDelete", ["gone", {}])).toBe(false);
    expect(stub.asked).toEqual([
      ["remove-link", "d1"],
      ["remove-link", "d1"],
    ]);
  });

  it("let the view write the links the core answered, and no other write of a link", () => {
    const stub = stubEdits();
    mounted = mount(stub.edits);
    const { g, handle, items } = mounted;
    handle.setEditable(true);
    handle.sync(items, "2026-12-16", [link("d1"), link("d2", { from: "b", to: "a" })]);
    expect(linkIdsOf(g).sort()).toEqual(["d1", "d2"]);
    expect(g.getLink("d1")).toMatchObject({ source: "a", target: "b", type: g.config.links.finish_to_start });
    // A change of the state of a link is written as an update of it.
    handle.sync(items, "2026-12-16", [link("d1", { violated: true }), link("d2", { from: "b", to: "a" })]);
    expect((g.getLink("d1") as unknown as { keel: GanttLink }).keel.violated).toBe(true);
    expect(g.callEvent("onBeforeLinkUpdate", ["d1", g.getLink("d1")])).toBe(false);
    // A link that the answer leaves out is taken off the chart.
    handle.sync(items, "2026-12-16", [link("d1", { violated: true })]);
    expect(linkIdsOf(g)).toEqual(["d1"]);
    handle.sync(items, "2026-12-16");
    expect(linkIdsOf(g)).toEqual([]);
    // None of this asked the view for an edit.
    expect(stub.asked).toEqual([]);
  });

  it("keep a link whose end is not on the chart out of it, and draw it once the end is", () => {
    mounted = mount(stubEdits().edits);
    const { g, handle, items } = mounted;
    const wanted = [link("d1", { to: "z" })];
    handle.sync(items, "2026-12-16", wanted);
    expect(linkIdsOf(g)).toEqual([]);
    const withZ = [...items, { ...(items[1] as GanttItem), id: "z", key: "KEEL-z", start: "2026-12-24", due: "2026-12-26" }];
    handle.sync(withZ, "2026-12-16", wanted);
    expect(linkIdsOf(g)).toEqual(["d1"]);
    // The end goes again (a filter hides it, or it is deleted): the link goes with it, and the stale one is not kept.
    handle.sync(items, "2026-12-16", wanted);
    expect(linkIdsOf(g)).toEqual([]);
  });

  it("keep what is read from the core while a link is dragged until the drag is over, and show it then", async () => {
    const stub = stubEdits();
    mounted = mount(stub.edits);
    const { g, handle, items } = mounted;
    handle.setEditable(true);
    g.callEvent("onLinkDragStart", ["a", false]);
    handle.sync(items, "2026-12-16", [link("d1")]);
    // A drag is not drawn over: the chart waits.
    expect(linkIdsOf(g)).toEqual([]);
    g.callEvent("onLinkDragEnd", [{}]);
    await microtask();
    expect(linkIdsOf(g)).toEqual(["d1"]);
  });

  it("keep a row's Delete key to the link: a row that has the focus asks for nothing with it", async () => {
    const stub = stubEdits();
    mounted = mount(stub.edits);
    const { handle, items } = mounted;
    handle.setEditable(true);
    handle.sync(items, "2026-12-16", [link("d1")]);
    await vi.waitFor(() => expect(rowOf("a")).not.toBeNull());
    const row = rowOf("a") as HTMLElement;
    row.focus();
    const key = new KeyboardEvent("keydown", { key: "Delete", bubbles: true, cancelable: true });
    row.dispatchEvent(key);
    expect(key.defaultPrevented).toBe(false);
    expect(stub.asked).toEqual([]);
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
