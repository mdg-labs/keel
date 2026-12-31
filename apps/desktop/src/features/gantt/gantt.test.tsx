import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { setViewport } from "@/test/viewport";
import {
  addItem,
  barIds,
  barOf,
  NOW,
  resetKeys,
  rowIds,
  rowOf,
  seed,
  seedOutline,
  untilDrawn,
} from "./test-support";

const ROW = ".gantt_grid_data .gantt_row";

const count = () => document.querySelector("[data-slot=toolbar-start] [data-slot=count]")?.textContent;

beforeEach(async () => {
  resetKeys();
  await setViewport(1280, 800);
  vi.useFakeTimers({ now: NOW, toFake: ["Date"] });
  installMatchMedia(false);
  window.localStorage.clear();
});

afterEach(async () => {
  await cleanup();
  clearMocks();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  window.localStorage.clear();
});

async function openGantt(path = "/projects/p1/gantt") {
  const app = await renderApp(path);
  await untilDrawn(() => expect(rowIds().length).toBeGreaterThan(0));
  await expect.element(page.getByRole("region", { name: "Timeline" })).toBeInTheDocument();
  return app;
}

describe("the outline", () => {
  it("shows the epics, tasks and subtasks in the order of the tree, with key, title, start and due", async () => {
    const shell = seed();
    seedOutline(shell);
    await openGantt();
    await vi.waitFor(() => expect(rowIds()).toEqual(["e2", "e1", "t1", "s1", "t2", "t3"]));

    const cells = (id: string) =>
      [...(rowOf(id)?.querySelectorAll(".gantt_cell") ?? [])].map((cell) => cell.textContent);
    expect(cells("e1")).toEqual(["KEEL-2", "Launch", "Dec 1, 2026", "in 4 days"]);
    expect(cells("t1")).toEqual(["KEEL-3", "Design", "Dec 3, 2026", "6 days ago"]);
    expect(cells("t2")).toEqual(["KEEL-5", "Review <b>docs</b>", "\u2014", "4 days ago"]);
    expect(cells("t3")).toEqual(["KEEL-6", "Undated", "\u2014", "\u2014"]);
    expect([...document.querySelectorAll(".gantt_grid_head_cell")].map((cell) => cell.textContent)).toEqual([
      "Key",
      "Title",
      "Start",
      "Due",
    ]);
    expect(count()).toBe("6 items");
  });

  it("writes a date relative to today within a week, with its exact date on hover and its day in the markup", async () => {
    const shell = seed();
    seedOutline(shell);
    await openGantt();
    await vi.waitFor(() => expect(rowOf("t1")).not.toBeNull());
    const due = rowOf("t1")?.querySelector(".gantt_cell:last-child time");
    expect(due?.textContent).toBe("6 days ago");
    expect(due?.getAttribute("datetime")).toBe("2026-12-10");
    expect(due?.getAttribute("title")).toBe("Dec 10, 2026");
    const start = rowOf("e1")?.querySelector(".gantt_cell:nth-child(3) time");
    expect(start?.textContent).toBe("Dec 1, 2026");
    expect(start?.getAttribute("title")).toBe("Dec 1, 2026");
    // The overdue mark does not depend on the words: "6 days ago" is overdue, "in 4 days" is not.
    expect(rowOf("t1")?.querySelector(".keel-overdue time")?.textContent).toBe("6 days ago");
    expect(rowOf("e1")?.querySelector(".keel-overdue")).toBeNull();
  });

  it("writes a title as text, never as markup", async () => {
    const shell = seed();
    seedOutline(shell);
    await openGantt();
    await vi.waitFor(() => expect(rowOf("t2")).not.toBeNull());
    expect(rowOf("t2")?.querySelector("b")).toBeNull();
    expect(rowOf("t2")?.querySelector(".keel-title")?.textContent).toBe("Review <b>docs</b>");
  });

  it("draws a bar for each item with a date, a one-day bar for one date and none for an item without", async () => {
    const shell = seed();
    seedOutline(shell);
    await openGantt();
    await vi.waitFor(() => expect(barIds().length).toBe(5));
    expect([...barIds()].sort()).toEqual(["e1", "e2", "s1", "t1", "t2"]);
    expect(barOf("t3")).toBeNull();
    // The end date of a bar is the day after its last day.
    expect(barOf("e1")?.getAttribute("aria-label")).toContain("Start date: 2026-12-01, End date: 2026-12-21");
    expect(barOf("t2")?.getAttribute("aria-label")).toContain("Start date: 2026-12-12, End date: 2026-12-13");
    expect(barOf("e2")?.getAttribute("aria-label")).toContain("Start date: 2026-12-28, End date: 2026-12-29");
    expect(rowOf("t3")).not.toBeNull();
  });

  it("colours a bar by the category of its status and draws no text on it", async () => {
    const shell = seed();
    seedOutline(shell);
    await openGantt();
    await vi.waitFor(() => expect(barIds().length).toBe(5));
    expect(barOf("t2")?.className).toContain("keel-bar-todo");
    expect(barOf("t1")?.className).toContain("keel-bar-in_progress");
    expect(barOf("s1")?.className).toContain("keel-bar-done");
    expect(barOf("t1")?.textContent).toBe("");
  });

  it("collapses and expands a parent without opening it", async () => {
    const shell = seed();
    seedOutline(shell);
    const { router } = await openGantt();
    await vi.waitFor(() => expect(rowIds()).toHaveLength(6));
    (rowOf("e1")?.querySelector(".gantt_tree_icon") as HTMLElement).click();
    await vi.waitFor(() => expect(rowIds()).toEqual(["e2", "e1", "t3"]));
    expect(barIds().sort()).toEqual(["e1", "e2"]);
    (rowOf("e1")?.querySelector(".gantt_tree_icon") as HTMLElement).click();
    await vi.waitFor(() => expect(rowIds()).toEqual(["e2", "e1", "t1", "s1", "t2", "t3"]));
    expect(router.state.location.search.item).toBeUndefined();
  });

  it("reads the outline without asking for the children of any parent", async () => {
    const shell = seed();
    for (let index = 1; index <= 12; index += 1) {
      addItem(shell, { id: `p${index}a`, kind: "epic", title: `Parent ${index}`, start: "2026-12-01" });
    }
    // The children are added after every parent, in another order than their parents and with ranks that run backwards.
    for (let index = 12; index >= 1; index -= 1) {
      addItem(shell, { id: `p${index}x`, title: "First", parent: `p${index}a`, rank: `${900 - index}` });
      addItem(shell, { id: `p${index}y`, title: "Second", parent: `p${index}a`, rank: `${800 - index}` });
    }
    await openGantt();
    const wanted = Array.from({ length: 12 }, (_, at) => [`p${at + 1}a`, `p${at + 1}x`, `p${at + 1}y`]).flat();
    await vi.waitFor(() => expect(rowIds().slice(0, 6)).toEqual(wanted.slice(0, 6)));
    expect(shell.callsOf("core_query:list_children")).toEqual([]);
    const sorts = shell
      .callsOf("core_query:items")
      .map((call) => (call.payload as { query: { sort?: { key: { type: string } }[] } }).query.sort?.[0]?.key.type);
    // The one page of the outline, whatever the number of parents; the other reads only count.
    expect(sorts.filter((key) => key === "tree")).toHaveLength(1);
  });

  it("puts an item whose parent the filter hides at the top, in the order of the tree", async () => {
    const shell = seed();
    seedOutline(shell);
    const only = encodeURIComponent(JSON.stringify({ v: 1, all: [{ field: "status", is: ["s-doing", "s-done"] }] }));
    await openGantt(`/projects/p1/gantt?filter=${only}`);
    await vi.waitFor(() => expect(rowIds()).toEqual(["t1", "s1"]));
    expect(count()).toBe("2 items");
  });
});

describe("opening an item", () => {
  it("opens the panel from a click on a row and marks the row of the open item", async () => {
    const shell = seed();
    seedOutline(shell);
    const { router } = await openGantt();
    await vi.waitFor(() => expect(rowIds()).toHaveLength(6));
    await userEvent.click(rowOf("t1")?.querySelector(".keel-title") as HTMLElement);
    await vi.waitFor(() => expect(router.state.location.search).toMatchObject({ item: "t1" }));
    await vi.waitFor(() => expect(rowOf("t1")?.className).toContain("gantt_selected"));
    expect(rowOf("e1")?.className).not.toContain("gantt_selected");
  });

  it("opens the panel from a click on a bar", async () => {
    const shell = seed();
    seedOutline(shell);
    const { router } = await openGantt();
    await vi.waitFor(() => expect(barIds()).toHaveLength(5));
    await userEvent.click(barOf("e1") as HTMLElement);
    await vi.waitFor(() => expect(router.state.location.search).toMatchObject({ item: "e1" }));
    await vi.waitFor(() => expect(rowOf("e1")?.className).toContain("gantt_selected"));
  });

  it("opens the panel with Enter on a focused row and moves between rows with the keys of a list", async () => {
    const shell = seed();
    seedOutline(shell);
    const { router } = await openGantt();
    await vi.waitFor(() => expect(rowIds()).toHaveLength(6));
    rowOf("e2")?.focus();
    await userEvent.keyboard("j");
    await vi.waitFor(() => expect(document.activeElement).toBe(rowOf("e1")));
    await userEvent.keyboard("{ArrowDown}");
    await vi.waitFor(() => expect(document.activeElement).toBe(rowOf("t1")));
    // Focus shows on the row and on its bar, and only there.
    expect(barOf("t1")?.className).toContain("keel-focus");
    expect(document.querySelectorAll(".keel-focus")).toHaveLength(1);
    await userEvent.keyboard("k");
    await vi.waitFor(() => expect(document.activeElement).toBe(rowOf("e1")));
    await userEvent.keyboard("{End}");
    await vi.waitFor(() => expect(document.activeElement).toBe(rowOf("t3")));
    await userEvent.keyboard("{Home}");
    await vi.waitFor(() => expect(document.activeElement).toBe(rowOf("e2")));
    expect(rowOf("e2")?.tabIndex).toBe(0);
    expect(rowOf("t3")?.tabIndex).toBe(-1);

    await userEvent.keyboard("{ArrowDown}{ArrowDown}");
    await vi.waitFor(() => expect(document.activeElement).toBe(rowOf("t1")));
    await userEvent.keyboard("{Enter}");
    await vi.waitFor(() => expect(router.state.location.search).toMatchObject({ item: "t1" }));
  });

  it("names every row, and the rows are the only places of the chart the Tab key stops at", async () => {
    const shell = seed();
    seedOutline(shell);
    await openGantt();
    await vi.waitFor(() => expect(rowIds()).toHaveLength(6));
    const chart = document.querySelector(".keel-gantt") as HTMLElement;
    const stops = [...chart.querySelectorAll<HTMLElement>("[tabindex]")].filter((element) => element.tabIndex >= 0);
    expect(stops.map((stop) => stop.dataset.taskId)).toEqual(["e2"]);
    for (const row of document.querySelectorAll<HTMLElement>(ROW)) {
      expect(row.getAttribute("aria-label")).toMatch(/^KEEL-\d+ /);
    }
  });
});

describe("a change made elsewhere", () => {
  it("redraws the rows and bars and keeps the scroll, the selection and the rows that are closed", async () => {
    const shell = seed();
    for (let index = 1; index <= 40; index += 1) {
      addItem(shell, { id: `m${index}`, title: `Many ${index}`, start: "2026-12-02", due: "2026-12-09" });
    }
    addItem(shell, { id: "e1", kind: "epic", title: "Epic", start: "2026-12-01", due: "2026-12-20", rank: "9000" });
    addItem(shell, { id: "c1", title: "Child", start: "2026-12-03", due: "2026-12-04", parent: "e1", rank: "9001" });
    const { router } = await openGantt();
    await vi.waitFor(() => expect(rowOf("e1")).toBeNull());
    const vertical = document.querySelector<HTMLElement>(".gantt_ver_scroll") as HTMLElement;
    vertical.scrollTop = 40 * 32;
    await vi.waitFor(() => expect(rowOf("e1")).not.toBeNull());
    (rowOf("e1")?.querySelector(".gantt_tree_icon") as HTMLElement).click();
    await vi.waitFor(() => expect(rowOf("c1")).toBeNull());
    await userEvent.click(rowOf("e1")?.querySelector(".keel-title") as HTMLElement);
    await vi.waitFor(() => expect(router.state.location.search).toMatchObject({ item: "e1" }));
    const scrolled = vertical.scrollTop;
    expect(scrolled).toBeGreaterThan(0);

    const item = shell.state.items.find((candidate) => candidate.id === "e1");
    if (!item) throw new Error("no epic");
    item.title = "Epic, renamed";
    item.due_date = "2026-12-24";
    await shell.emitChange([{ type: "item", id: "e1" }]);
    await vi.waitFor(() => expect(rowOf("e1")?.textContent).toContain("Epic, renamed"));
    expect(rowOf("e1")?.textContent).toContain("Dec 24, 2026");
    expect(barOf("e1")?.getAttribute("aria-label")).toContain("End date: 2026-12-25");
    expect(vertical.scrollTop).toBe(scrolled);
    expect(rowOf("e1")?.className).toContain("gantt_selected");
    expect(rowOf("c1")).toBeNull();
  });

  it("gives the keyboard focus back to the row that had it when the row is drawn again", async () => {
    const shell = seed();
    seedOutline(shell);
    await openGantt();
    await vi.waitFor(() => expect(rowIds()).toHaveLength(6));
    rowOf("t1")?.focus();
    await vi.waitFor(() => expect(barOf("t1")?.className).toContain("keel-focus"));
    const item = shell.state.items.find((candidate) => candidate.id === "t1");
    if (!item) throw new Error("no task");
    item.title = "Design, renamed";
    await shell.emitChange([{ type: "item", id: "t1" }]);
    await vi.waitFor(() => expect(rowOf("t1")?.textContent).toContain("Design, renamed"));
    await vi.waitFor(() => expect(document.activeElement).toBe(rowOf("t1")));
    expect(barOf("t1")?.className).toContain("keel-focus");
  });

  it("keeps the keyboard focus on its row when the pane is resized", async () => {
    const shell = seed();
    seedOutline(shell);
    await openGantt();
    await vi.waitFor(() => expect(rowIds()).toHaveLength(6));
    rowOf("t1")?.focus();
    await vi.waitFor(() => expect(barOf("t1")?.className).toContain("keel-focus"));
    const removed: Element[] = [];
    const observer = new MutationObserver((records) => {
      for (const record of records) for (const node of record.removedNodes) if (node instanceof Element) removed.push(node);
    });
    observer.observe(document.body, { subtree: true, childList: true });
    // The width of the pane changes the columns the grid has room for, which draws the rows again.
    await page.viewport(900, 800);
    await vi.waitFor(() => expect(removed.some((node) => node.matches(".gantt_row"))).toBe(true));
    observer.disconnect();
    await vi.waitFor(() => expect(document.activeElement).toBe(rowOf("t1")));
    expect(barOf("t1")?.className).toContain("keel-focus");
  });

  it("keeps a closed row that was under a parent which is gone, instead of drawing it again open", async () => {
    const shell = seed();
    seedOutline(shell);
    await openGantt();
    await vi.waitFor(() => expect(rowIds()).toEqual(["e2", "e1", "t1", "s1", "t2", "t3"]));
    (rowOf("t1")?.querySelector(".gantt_tree_icon") as HTMLElement).click();
    await vi.waitFor(() => expect(rowIds()).toEqual(["e2", "e1", "t1", "t2", "t3"]));

    // The epic goes, and the rows that were under it are at the top.
    shell.state.items = shell.state.items.filter((candidate) => candidate.id !== "e1");
    shell.state.parents.set("t1", "p1");
    shell.state.parents.set("t2", "p1");
    await shell.emitChange([{ type: "item", id: "e1" }]);
    await vi.waitFor(() => expect(rowOf("e1")).toBeNull());
    expect(rowIds()).toEqual(["e2", "t1", "t2", "t3"]);
    expect(barOf("s1")).toBeNull();
    (rowOf("t1")?.querySelector(".gantt_tree_icon") as HTMLElement).click();
    await vi.waitFor(() => expect(rowIds()).toEqual(["e2", "t1", "s1", "t2", "t3"]));
  });

  it("moves, adds and removes rows when items change elsewhere", async () => {
    const shell = seed();
    seedOutline(shell);
    await openGantt();
    await vi.waitFor(() => expect(rowIds()).toEqual(["e2", "e1", "t1", "s1", "t2", "t3"]));

    shell.state.parents.set("t2", "e2");
    shell.state.items = shell.state.items.filter((candidate) => candidate.id !== "t3");
    addItem(shell, { id: "t4", title: "Brand new", start: "2026-12-14", due: "2026-12-15", parent: "e1", rank: "2.5" });
    await shell.emitChange([{ type: "item", id: "t2" }]);
    // A new item is the last of its parent's children, whatever its rank says.
    await vi.waitFor(() => expect(rowIds()).toEqual(["e2", "t2", "e1", "t1", "s1", "t4"]));
    expect(barOf("t4")).not.toBeNull();
    expect(count()).toBe("6 items");
  });
});
