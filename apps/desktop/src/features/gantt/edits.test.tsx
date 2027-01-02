// The edits of the Gantt chart: a bar moved or resized, a row dropped and the keys, each sent to
// the core as one command with the pointer driving the library's own drag. The chart is drawn in
// the week scale, in which a day is 72 / 7 pixels wide.
import { notifyManager } from "@tanstack/react-query";
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { addDays } from "@/features/filters/ast";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { execute } from "@/lib/core";
import { refuse } from "@/test/mock-core";
import { setViewport } from "@/test/viewport";
import {
  addItem,
  barOf,
  chartSettled,
  DRAWN_WITHIN,
  failReads,
  NOW,
  resetKeys,
  rowIds,
  rowOf,
  seed,
  seedOutline,
  untilDrawn,
  type Shell,
} from "./test-support";

const DAY_PX = 72 / 7;

beforeEach(async () => {
  resetKeys();
  await setViewport(1280, 800);
  vi.useFakeTimers({ now: NOW, toFake: ["Date"] });
  installMatchMedia(false);
  window.localStorage.clear();
});

afterEach(async () => {
  restoreNotifications();
  await cleanup();
  clearMocks();
  vi.useRealTimers();
  vi.restoreAllMocks();
  window.localStorage.clear();
});

/**
 * Makes the query client tell its observers 40 ms after a read ends instead of at once, as a busy
 * page does: what the views are told then comes after what the hook of the edit did when its reads
 * ended, so a chart that took its items from a late notification would draw the old ones meanwhile.
 */
function delayNotifications() {
  notifyManager.setScheduler((callback) => {
    setTimeout(callback, 40);
  });
}

function restoreNotifications() {
  notifyManager.setScheduler((callback) => {
    setTimeout(callback, 0);
  });
}

async function ready(path = "/projects/p1/gantt") {
  const app = await renderApp(path);
  await untilDrawn(() => expect(rowIds()).toHaveLength(6));
  return app;
}

/** The chart with the outline of most tests; the bar of `e2` (one day, 28 December) is never moved, so the others are read against it. */
async function outline(options: { readOnly?: boolean } = {}) {
  const shell = seed(options);
  seedOutline(shell);
  const app = await ready();
  return { shell, ...app };
}

const timeline = () => document.querySelector(".gantt_task_bg") as HTMLElement;

/** The days a bar covers as the chart draws it, read from its place against the bar of `e2`. */
function daysOf(id: string): string | null {
  const bar = barOf(id);
  const anchor = barOf("e2");
  if (!bar || !anchor) return null;
  const from = Math.round((parseFloat(bar.style.left) - parseFloat(anchor.style.left)) / DAY_PX);
  const length = Math.max(1, Math.round(parseFloat(bar.style.width) / DAY_PX));
  const first = addDays("2026-12-28", from);
  return `${first}..${addDays(first, length - 1)}`;
}

/** The pointer goes down at `grab` in `element`, moves `days` days to the right and comes up. */
async function dragFrom(element: HTMLElement, grab: { x: number; y: number }, days: number, below = 0) {
  const box = element.getBoundingClientRect();
  const lane = timeline().getBoundingClientRect();
  await userEvent.dragAndDrop(element, timeline(), {
    sourcePosition: grab,
    targetPosition: { x: box.left + grab.x + days * DAY_PX - lane.left, y: box.top + grab.y + below - lane.top },
    force: true,
  } as never);
}

const dragBar = async (id: string, days: number) => {
  await chartSettled();
  const bar = barOf(id) as HTMLElement;
  const { width, height } = bar.getBoundingClientRect();
  return dragFrom(bar, { x: width / 2, y: height / 2 }, days);
};

/**
 * Drags an end of a bar, which has its handle while the pointer is over the bar. The chart draws
 * its bars again while the reads of the outline end, which replaces the bar the pointer is over:
 * the hover is tried again with the bar that is there, until its handle is in the document.
 */
async function dragEnd(id: string, end: "left" | "right", days: number) {
  await chartSettled();
  const handle = await vi.waitFor(
    async () => {
      const bar = barOf(id) as HTMLElement;
      await userEvent.hover(bar);
      // The chart may have been drawn again during a slow hover, which replaces the bar.
      await chartSettled();
      const found = bar.querySelector<HTMLElement>(
        `.gantt_task_drag[data-bind-property="${end === "left" ? "start_date" : "end_date"}"]`,
      );
      if (!found?.isConnected) throw new Error(`the ${end} handle of ${id} is not in the document`);
      return found;
    },
    { timeout: DRAWN_WITHIN },
  );
  const { width, height } = handle.getBoundingClientRect();
  await dragFrom(handle, { x: width / 2, y: height / 2 }, days);
}

/** Drops the row `id` on the row `onto`: `at` is how far down that row, from 0 to 1 (the top quarter is before it, below 0.6 is after it, between is under it). */
async function dragRow(id: string, onto: string, at: number) {
  await chartSettled();
  const target = rowOf(onto) as HTMLElement;
  await userEvent.dragAndDrop(rowOf(id) as HTMLElement, target, {
    sourcePosition: { x: 90, y: 16 },
    targetPosition: { x: 90, y: target.getBoundingClientRect().height * at },
    force: true,
  } as never);
}

const calls = (shell: Shell, type: string) =>
  shell.callsOf(`core_execute:${type}`).map((call) => (call.payload as { command: unknown }).command);
const updates = (shell: Shell) => calls(shell, "update_item");
const moves = (shell: Shell) => calls(shell, "move_item");

const update = (id: string, start: unknown, due: unknown) => ({
  type: "update_item",
  id,
  start_date: start,
  due_date: due,
});
/** The inverse of an edit of dates, as the core makes it: an `UpdateItem` that puts the dates back. */
const restore = (id: string, start: unknown, due: unknown) => ({
  ...update(id, start, due),
  title: null,
  priority: { type: "keep" },
});
const keep = { type: "keep" };
const set = (value: string) => ({ type: "set", value });
const toast = (title: string) => page.getByText(title, { exact: true });
const undo = () => page.getByRole("button", { name: "Undo", exact: true });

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
 * Writes down what `read` gives after every change of the page and at every frame, so that a frame
 * that shows something for a moment is in the list. `dropped` is the place in `seen` of what was
 * shown when the pointer came up, before anything that came of the drop: `seen.slice(dropped)`
 * is that and everything shown after it.
 */
function watch(read: () => string) {
  const seen: string[] = [];
  const look = () => {
    const now = read();
    if (seen[seen.length - 1] !== now) seen.push(now);
  };
  look();
  const observer = new MutationObserver(look);
  observer.observe(document.body, { subtree: true, childList: true, attributes: true });
  let dropped = -1;
  const lift = () => {
    look();
    if (dropped < 0) dropped = seen.length - 1;
  };
  window.addEventListener("pointerup", lift, true);
  let frame = 0;
  const loop = () => {
    look();
    frame = requestAnimationFrame(loop);
  };
  loop();
  return {
    seen,
    get dropped() {
      return dropped;
    },
    stop: () => {
      observer.disconnect();
      window.removeEventListener("pointerup", lift, true);
      cancelAnimationFrame(frame);
    },
  };
}

/** What the core stores of an item's dates. */
const stored = (shell: Shell, id: string) => {
  const item = shell.state.items.find((candidate) => candidate.id === id);
  return `${item?.start_date}..${item?.due_date}`;
};

describe("a bar moved by dragging", () => {
  it("sends one UpdateItem that moves start and due by the same days, and shows the core's dates", async () => {
    const { shell } = await outline();
    expect(daysOf("t1")).toBe("2026-12-03..2026-12-10");
    await dragBar("t1", 3);
    await vi.waitFor(() => expect(daysOf("t1")).toBe("2026-12-06..2026-12-13"));
    expect(updates(shell)).toEqual([update("t1", set("2026-12-06"), set("2026-12-13"))]);
    expect(stored(shell, "t1")).toBe("2026-12-06..2026-12-13");
    await expect.element(toast("Rescheduled KEEL-3")).toBeInTheDocument();
    // Nothing else moved with it.
    expect(daysOf("s1")).toBe("2026-12-04..2026-12-06");
    expect(daysOf("e1")).toBe("2026-12-01..2026-12-20");
    expect(shell.callsOf("core_execute")).toHaveLength(1);
  });

  it("moves back to the earlier days, and the one date of an item that has one", async () => {
    const { shell } = await outline();
    await dragBar("t2", -2);
    await vi.waitFor(() => expect(daysOf("t2")).toBe("2026-12-10..2026-12-10"));
    expect(updates(shell)).toEqual([update("t2", keep, set("2026-12-10"))]);
  });

  it("sends nothing for a drop on the day it was lifted from", async () => {
    const { shell } = await outline();
    await dragBar("t1", 0);
    await new Promise((resolve) => setTimeout(resolve, 150));
    expect(updates(shell)).toEqual([]);
    expect(daysOf("t1")).toBe("2026-12-03..2026-12-10");
  });

  it("offers Undo in the toast, and undo puts the bar back", async () => {
    const { shell } = await outline();
    await dragBar("t1", 3);
    await vi.waitFor(() => expect(daysOf("t1")).toBe("2026-12-06..2026-12-13"));
    await undo().click();
    await vi.waitFor(() => expect(daysOf("t1")).toBe("2026-12-03..2026-12-10"));
    expect(updates(shell)).toEqual([
      update("t1", set("2026-12-06"), set("2026-12-13")),
      restore("t1", set("2026-12-03"), set("2026-12-10")),
    ]);
    expect(stored(shell, "t1")).toBe("2026-12-03..2026-12-10");
  });

  it("shows the dropped days while the answer is on its way, with no frame on the old ones, and the core's dates after it", async () => {
    const { shell } = await outline();
    const release = hold(shell, "core_execute:update_item");
    const watched = watch(() => daysOf("t1") ?? "none");
    await dragBar("t1", 3);
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    expect(watched.dropped).toBeGreaterThan(-1);
    // From the drop to the answer the chart never shows the days it was lifted from.
    await new Promise((resolve) => setTimeout(resolve, 150));
    expect(watched.seen.slice(watched.dropped)).toEqual(["2026-12-06..2026-12-13"]);
    release();
    await expect.element(toast("Rescheduled KEEL-3")).toBeInTheDocument();
    watched.stop();
    expect(watched.seen.slice(watched.dropped)).toEqual(["2026-12-06..2026-12-13"]);
  });

  it("shows the dropped days until the items are read again, also when the views are told late", async () => {
    const { shell } = await outline();
    delayNotifications();
    const watched = watch(() => daysOf("t1") ?? "none");
    await dragBar("t1", 3);
    await expect.element(toast("Rescheduled KEEL-3")).toBeInTheDocument();
    await new Promise((resolve) => setTimeout(resolve, 300));
    watched.stop();
    expect(stored(shell, "t1")).toBe("2026-12-06..2026-12-13");
    expect(watched.seen.slice(watched.dropped)).toEqual(["2026-12-06..2026-12-13"]);
    expect(daysOf("t1")).toBe("2026-12-06..2026-12-13");
  });

  it("goes back once and never shows the dropped days again for a refused drag, also when the views are told late", async () => {
    const { shell } = await outline();
    delayNotifications();
    shell.state.failNext.set(
      "core_execute:update_item",
      refuse({ kind: "validation", message: "invalid: the due date is not a date" }),
    );
    const watched = watch(() => daysOf("t1") ?? "none");
    await dragBar("t1", 3);
    await expect.element(toast("Could not reschedule KEEL-3")).toBeInTheDocument();
    await new Promise((resolve) => setTimeout(resolve, 300));
    watched.stop();
    expect(watched.seen.slice(watched.dropped)).toEqual([
      "2026-12-06..2026-12-13",
      "2026-12-03..2026-12-10",
    ]);
  });

  it("moves the bar from the days it was dropped on to the old ones for Undo, also when the views are told late", async () => {
    await outline();
    delayNotifications();
    await dragBar("t1", 3);
    await vi.waitFor(() => expect(daysOf("t1")).toBe("2026-12-06..2026-12-13"));
    await new Promise((resolve) => setTimeout(resolve, 300));
    const watched = watch(() => daysOf("t1") ?? "none");
    await undo().click();
    await vi.waitFor(() => expect(daysOf("t1")).toBe("2026-12-03..2026-12-10"));
    await new Promise((resolve) => setTimeout(resolve, 300));
    watched.stop();
    expect(watched.seen).toEqual(["2026-12-06..2026-12-13", "2026-12-03..2026-12-10"]);
  });

  it("draws the due date as overdue by the dropped dates while the answer is on its way, and as it is not once it is moved to today or later", async () => {
    const { shell } = await outline();
    const overdue = () => rowOf("t1")?.querySelector(".keel-overdue") !== null;
    // `t1` is due on 10 December, before the 16th, and not done.
    expect(overdue()).toBe(true);
    const release = hold(shell, "core_execute:update_item");
    await dragBar("t1", 8);
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    await vi.waitFor(() => expect(daysOf("t1")).toBe("2026-12-11..2026-12-18"));
    expect(overdue()).toBe(false);
    release();
    await expect.element(toast("Rescheduled KEEL-3")).toBeInTheDocument();
    expect(overdue()).toBe(false);
  });

  it("draws the due date as overdue when the bar is dropped before today, while the answer is on its way", async () => {
    const { shell } = await outline();
    const release = hold(shell, "core_execute:update_item");
    await dragBar("t1", 8);
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    release();
    await expect.element(toast("Rescheduled KEEL-3")).toBeInTheDocument();
    const overdue = () => rowOf("t1")?.querySelector(".keel-overdue") !== null;
    expect(overdue()).toBe(false);
    const again = hold(shell, "core_execute:update_item");
    await dragBar("t1", -8);
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(2));
    await vi.waitFor(() => expect(daysOf("t1")).toBe("2026-12-03..2026-12-10"));
    expect(overdue()).toBe(true);
    again();
  });

  it("shows the dates the core corrected it to, not the dropped ones", async () => {
    const { shell } = await outline();
    const internals = (
      window as unknown as {
        __TAURI_INTERNALS__: { invoke: (command: string, args: unknown, options: unknown) => Promise<unknown> };
      }
    ).__TAURI_INTERNALS__;
    const invoke = internals.invoke;
    // The core makes the due date the 14th whatever it was asked for.
    internals.invoke = async (command, args, options) => {
      const answer = await invoke(command, args, options);
      const edit = command === "core_execute" ? (args as { command: { type: string; id: string } }).command : null;
      if (edit?.type === "update_item") {
        const item = shell.state.items.find((candidate) => candidate.id === edit.id);
        if (item) item.due_date = "2026-12-14";
      }
      return answer;
    };
    await dragBar("t1", 3);
    await vi.waitFor(() => expect(daysOf("t1")).toBe("2026-12-06..2026-12-14"));
    await new Promise((resolve) => setTimeout(resolve, 150));
    expect(daysOf("t1")).toBe("2026-12-06..2026-12-14");
    expect(updates(shell)).toHaveLength(1);
  });

  it("puts the bar back and shows the core's message when the core refuses, with no frame at the old days before the answer", async () => {
    const { shell } = await outline();
    const release = hold(shell, "core_execute:update_item");
    shell.state.failNext.set(
      "core_execute:update_item",
      refuse({ kind: "validation", message: "invalid: the due date is not a date" }),
    );
    const watched = watch(() => daysOf("t1") ?? "none");
    await dragBar("t1", 3);
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    expect(watched.dropped).toBeGreaterThan(-1);
    await new Promise((resolve) => setTimeout(resolve, 150));
    expect(watched.seen.slice(watched.dropped)).toEqual(["2026-12-06..2026-12-13"]);
    release();
    await expect.element(page.getByText("invalid: the due date is not a date", { exact: false })).toBeInTheDocument();
    await expect.element(toast("Could not reschedule KEEL-3")).toBeInTheDocument();
    watched.stop();
    expect(daysOf("t1")).toBe("2026-12-03..2026-12-10");
    // After the answer it went back once and never to the dropped days again.
    expect(watched.seen.slice(watched.dropped)).toEqual(["2026-12-06..2026-12-13", "2026-12-03..2026-12-10"]);
    expect(stored(shell, "t1")).toBe("2026-12-03..2026-12-10");
    expect(undo().elements()).toHaveLength(0);
  });

  it("puts the bar back for an item that was deleted meanwhile, with the core's message", async () => {
    const { shell } = await outline();
    const gone = shell.state.items.find((item) => item.id === "t1");
    if (gone) gone.tombstone = { deleted_at: 1, deleted_by: "u1" };
    await dragBar("t1", 3);
    await expect.element(page.getByText("invalid: item t1 is deleted", { exact: false })).toBeInTheDocument();
    expect(daysOf("t1")).toBe("2026-12-03..2026-12-10");
    expect(stored(shell, "t1")).toBe("2026-12-03..2026-12-10");
  });

  it("does not start a second drag while one is on its way", async () => {
    const { shell } = await outline();
    const release = hold(shell, "core_execute:update_item");
    await dragBar("t1", 3);
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    await dragBar("t2", 2);
    await new Promise((resolve) => setTimeout(resolve, 150));
    expect(updates(shell)).toHaveLength(1);
    expect(daysOf("t2")).toBe("2026-12-12..2026-12-12");
    release();
    await vi.waitFor(() => expect(toast("Rescheduled KEEL-3").elements()).toHaveLength(1));
    // Once it is answered the next drag goes through.
    await dragBar("t2", 2);
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(2));
    expect(updates(shell)[1]).toEqual(update("t2", keep, set("2026-12-14")));
  });
});

describe("an end of a bar dragged", () => {
  it("sends the start date alone for the left end, and the due date alone for the right one", async () => {
    const { shell } = await outline();
    await dragEnd("t1", "left", -2);
    await vi.waitFor(() => expect(daysOf("t1")).toBe("2026-12-01..2026-12-10"));
    expect(updates(shell)).toEqual([update("t1", set("2026-12-01"), keep)]);
    await dragEnd("t1", "right", 4);
    await vi.waitFor(() => expect(daysOf("t1")).toBe("2026-12-01..2026-12-14"));
    expect(updates(shell)).toEqual([
      update("t1", set("2026-12-01"), keep),
      update("t1", keep, set("2026-12-14")),
    ]);
    expect(stored(shell, "t1")).toBe("2026-12-01..2026-12-14");
  });

  it("gives an item with one date the other one when its other end is dragged", async () => {
    const { shell } = await outline();
    await dragEnd("t2", "left", -3);
    await vi.waitFor(() => expect(daysOf("t2")).toBe("2026-12-09..2026-12-12"));
    expect(updates(shell)).toEqual([update("t2", set("2026-12-09"), keep)]);
  });

  it("offers Undo for a resize, and undo takes the date back", async () => {
    const { shell } = await outline();
    await dragEnd("t1", "right", 3);
    await vi.waitFor(() => expect(daysOf("t1")).toBe("2026-12-03..2026-12-13"));
    await undo().click();
    await vi.waitFor(() => expect(daysOf("t1")).toBe("2026-12-03..2026-12-10"));
    expect(updates(shell)[1]).toEqual(restore("t1", keep, set("2026-12-10")));
  });

  it("puts the bar back when the core refuses the resize", async () => {
    const { shell } = await outline();
    shell.state.failNext.set(
      "core_execute:update_item",
      refuse({ kind: "validation", message: "invalid: the due date is before the start date" }),
    );
    await dragEnd("t1", "right", 3);
    await expect
      .element(page.getByText("invalid: the due date is before the start date", { exact: false }))
      .toBeInTheDocument();
    expect(daysOf("t1")).toBe("2026-12-03..2026-12-10");
  });
});

/**
 * Items at the top of the project `p1` in the order of `ids`, among them `o`, whose parent `x` is a
 * deleted epic: the core shows `o` under the project (its nearest live ancestor), but `o` is not a
 * child of the project, so the core refuses it as the sibling to go after. The mock does not model
 * the nearest live ancestor, so what it answers for the live rows is changed to say so.
 */
async function orphaned(ids: readonly string[]) {
  const shell = seed();
  for (const id of ids) {
    addItem(shell, { id, kind: id === "e1" ? "epic" : "task", title: id, start: "2026-12-14", due: "2026-12-16" });
  }
  const deleted = addItem(shell, { id: "x", kind: "epic", title: "Gone" });
  deleted.tombstone = { deleted_at: shell.state.now, deleted_by: "u1" };
  shell.state.parents.set("o", "x");
  const internals = (
    window as unknown as {
      __TAURI_INTERNALS__: { invoke: (command: string, args: unknown, options: unknown) => Promise<unknown> };
    }
  ).__TAURI_INTERNALS__;
  const invoke = internals.invoke;
  internals.invoke = async (command, args, options) => {
    const answer = (await invoke(command, args, options)) as { type?: string; value?: { rows: { node: { id: string }; shown_parent?: string }[] } };
    const query = command === "core_query" ? (args as { query: { include_deleted?: boolean } }).query : null;
    if (!query || query.include_deleted || answer.type !== "items" || !answer.value) return answer;
    for (const row of answer.value.rows) if (row.shown_parent === "x") row.shown_parent = "p1";
    return answer;
  };
  await renderApp("/projects/p1/gantt");
  await untilDrawn(() => expect(rowIds()).toHaveLength(ids.length));
  return shell;
}

describe("a row dropped after a row that is shown under its parent but is not its child", () => {
  it("goes after the last row above the drop that is a child of the parent, which the core accepts", async () => {
    const shell = await orphaned(["a", "e1", "t", "o"]);
    expect(rowIds()).toEqual(["a", "e1", "t", "o"]);
    await dragRow("t", "o", 0.8);
    await expect.element(toast("Moved KEEL-3")).toBeInTheDocument();
    expect(moves(shell)).toEqual([{ type: "move_item", id: "t", new_parent: "p1", place: { type: "after", value: "e1" } }]);
    expect(shell.callsOf("core_query:list_children").some((call) => (call.payload as { query: { include_deleted?: boolean } }).query.include_deleted === true)).toBe(true);
    expect(shell.state.parents.get("t")).toBe("p1");
  });

  it("goes first when no row above the drop is a child of the parent", async () => {
    const shell = await orphaned(["t", "o"]);
    expect(rowIds()).toEqual(["t", "o"]);
    await dragRow("t", "o", 0.8);
    await expect.element(toast("Moved KEEL-1")).toBeInTheDocument();
    expect(moves(shell)).toEqual([{ type: "move_item", id: "t", new_parent: "p1", place: { type: "first" } }]);
  });

  it("sends nothing and puts the row back when the children of the parent cannot be read", async () => {
    const shell = await orphaned(["a", "e1", "t", "o"]);
    const release = hold(shell, "core_query:list_children");
    shell.state.failNext.set("core_query:list_children", refuse({ kind: "storage", message: "storage: the index is busy" }));
    await dragRow("t", "o", 0.8);
    // Until the read is answered the row is shown where it was dropped.
    await vi.waitFor(() => expect(rowIds()).toEqual(["a", "e1", "o", "t"]));
    release();
    await expect.element(toast("Could not move KEEL-3")).toBeInTheDocument();
    await expect.element(page.getByText("storage: the index is busy", { exact: false })).toBeInTheDocument();
    expect(moves(shell)).toEqual([]);
    expect(rowIds()).toEqual(["a", "e1", "t", "o"]);
    expect(undo().elements()).toHaveLength(0);
    // The turn is given back: the next drop goes through.
    await dragRow("t", "e1", 0.1);
    await vi.waitFor(() => expect(moves(shell)).toHaveLength(1));
  });
});

describe("a row dropped", () => {
  it("sends one MoveItem with the new parent and the sibling it goes after, and shows the order the core made", async () => {
    const { shell } = await outline();
    expect(rowIds()).toEqual(["e2", "e1", "t1", "s1", "t2", "t3"]);
    // The top quarter of "Launch": before it, among the items of the project.
    await dragRow("t3", "e1", 0.1);
    await vi.waitFor(() => expect(rowIds()).toEqual(["e2", "t3", "e1", "t1", "s1", "t2"]));
    expect(moves(shell)).toEqual([
      { type: "move_item", id: "t3", new_parent: "p1", place: { type: "after", value: "e2" } },
    ]);
    await expect.element(toast("Moved KEEL-6")).toBeInTheDocument();
    expect(shell.callsOf("core_execute")).toHaveLength(1);
  });

  it("puts a row under the row it is dropped on, as its first child", async () => {
    const { shell } = await outline();
    await dragRow("s1", "t2", 0.5);
    await vi.waitFor(() => expect(rowIds()).toEqual(["e2", "e1", "t1", "t2", "s1", "t3"]));
    expect(moves(shell)).toEqual([
      { type: "move_item", id: "s1", new_parent: "t2", place: { type: "first" } },
    ]);
  });

  it("puts a row first among the items of the project when it is dropped above the first row", async () => {
    const { shell } = await outline();
    await dragRow("t3", "e2", 0.1);
    await vi.waitFor(() => expect(rowIds()[0]).toBe("t3"));
    expect(moves(shell)).toEqual([{ type: "move_item", id: "t3", new_parent: "p1", place: { type: "first" } }]);
  });

  it("sends nothing for a row dropped where it is", async () => {
    const { shell } = await outline();
    await dragRow("e1", "e1", 0.1);
    await new Promise((resolve) => setTimeout(resolve, 150));
    expect(moves(shell)).toEqual([]);
    expect(rowIds()).toEqual(["e2", "e1", "t1", "s1", "t2", "t3"]);
  });

  it("offers Undo in the toast, and undo moves the row back", async () => {
    const { shell } = await outline();
    await dragRow("t3", "e1", 0.1);
    await vi.waitFor(() => expect(rowIds()).toEqual(["e2", "t3", "e1", "t1", "s1", "t2"]));
    await undo().click();
    await vi.waitFor(() => expect(rowIds()).toEqual(["e2", "e1", "t1", "s1", "t2", "t3"]));
    expect(moves(shell)[1]).toEqual({ type: "move_item", id: "t3", new_parent: "p1", place: { type: "after", value: "e1" } });
  });

  it("restores the order and shows the core's message for a move the core refuses, with the row shown where it was dropped until then", async () => {
    const { shell } = await outline();
    const release = hold(shell, "core_execute:move_item");
    shell.state.failNext.set(
      "core_execute:move_item",
      refuse({ kind: "validation", message: "invalid: a Subtask cannot be placed under a Project" }),
    );
    const watched = watch(() => rowIds().join(" "));
    // The subtask goes to the top of the outline, under the project.
    await dragRow("s1", "t3", 0.8);
    await vi.waitFor(() => expect(moves(shell)).toHaveLength(1));
    expect(watched.dropped).toBeGreaterThan(-1);
    await new Promise((resolve) => setTimeout(resolve, 150));
    expect(watched.seen.slice(watched.dropped)).toEqual(["e2 e1 t1 s1 t2 t3", "e2 e1 t1 t2 t3 s1"]);
    release();
    await expect
      .element(page.getByText("invalid: a Subtask cannot be placed under a Project", { exact: false }))
      .toBeInTheDocument();
    await expect.element(toast("Could not move KEEL-4")).toBeInTheDocument();
    watched.stop();
    expect(rowIds()).toEqual(["e2", "e1", "t1", "s1", "t2", "t3"]);
    expect(watched.seen.slice(watched.dropped)).toEqual(["e2 e1 t1 s1 t2 t3", "e2 e1 t1 t2 t3 s1", "e2 e1 t1 s1 t2 t3"]);
    expect(undo().elements()).toHaveLength(0);
  });

  it("shows the dropped order until the items are read again, also when the views are told late", async () => {
    const { shell } = await outline();
    delayNotifications();
    const watched = watch(() => rowIds().join(" "));
    await dragRow("t3", "e1", 0.1);
    await expect.element(toast("Moved KEEL-6")).toBeInTheDocument();
    await new Promise((resolve) => setTimeout(resolve, 300));
    watched.stop();
    expect(moves(shell)).toHaveLength(1);
    expect(watched.seen.slice(watched.dropped)).toEqual(["e2 e1 t1 s1 t2 t3", "e2 t3 e1 t1 s1 t2"]);
    expect(rowIds()).toEqual(["e2", "t3", "e1", "t1", "s1", "t2"]);
  });

  it("shows the order the core made, and no other, for a row dropped under a parent with one child whose order had not been read", async () => {
    // `t4` is the only child of `e2` and has the later rank, so the rank puts `t3` above it once
    // `e2` has two children, while the tree puts `t3` after it.
    const shell = seed();
    seedOutline(shell);
    addItem(shell, { id: "t4", title: "Ship", parent: "e2", rank: "900" });
    await renderApp("/projects/p1/gantt");
    await untilDrawn(() => expect(rowIds()).toHaveLength(7));
    expect(rowIds()).toEqual(["e2", "t4", "e1", "t1", "s1", "t2", "t3"]);
    const watched = watch(() => rowIds().join(" "));
    await dragRow("t3", "t4", 0.8);
    await expect.element(toast("Moved KEEL-6")).toBeInTheDocument();
    await new Promise((resolve) => setTimeout(resolve, 300));
    watched.stop();
    expect(moves(shell)).toEqual([
      { type: "move_item", id: "t3", new_parent: "e2", place: { type: "after", value: "t4" } },
    ]);
    expect(watched.seen.slice(watched.dropped)).toEqual(["e2 t4 e1 t1 s1 t2 t3", "e2 t4 t3 e1 t1 s1 t2"]);
    expect(rowIds()).toEqual(["e2", "t4", "t3", "e1", "t1", "s1", "t2"]);
  });

  it("shows the order the core made, and no other, for a row dropped to the top of a project whose one item had no order read", async () => {
    // `e1` is the only item at the top and has the earlier rank, so the rank puts `t5` after it
    // once the top has two, while the tree puts `t5` first.
    const shell = seed();
    addItem(shell, { id: "e1", kind: "epic", title: "Launch", start: "2026-12-01", due: "2026-12-20", rank: "900" });
    addItem(shell, { id: "t5", title: "Ship", due: "2026-12-10", parent: "e1", rank: "950" });
    addItem(shell, { id: "t6", title: "Pack", due: "2026-12-12", parent: "e1", rank: "002" });
    await renderApp("/projects/p1/gantt");
    await untilDrawn(() => expect(rowIds()).toHaveLength(3));
    expect(rowIds()).toEqual(["e1", "t5", "t6"]);
    const watched = watch(() => rowIds().join(" "));
    await dragRow("t5", "e1", 0.1);
    await expect.element(toast("Moved KEEL-2")).toBeInTheDocument();
    await new Promise((resolve) => setTimeout(resolve, 300));
    watched.stop();
    expect(moves(shell)).toEqual([
      { type: "move_item", id: "t5", new_parent: "p1", place: { type: "first" } },
    ]);
    expect(watched.seen.slice(watched.dropped)).toEqual(["e1 t5 t6", "t5 e1 t6"]);
    expect(rowIds()).toEqual(["t5", "e1", "t6"]);
  });

  it("goes back once for a refused move, also when the views are told late", async () => {
    const { shell } = await outline();
    delayNotifications();
    shell.state.failNext.set(
      "core_execute:move_item",
      refuse({ kind: "validation", message: "invalid: a Subtask cannot be placed under a Project" }),
    );
    const watched = watch(() => rowIds().join(" "));
    await dragRow("s1", "t3", 0.8);
    await expect.element(toast("Could not move KEEL-4")).toBeInTheDocument();
    await new Promise((resolve) => setTimeout(resolve, 300));
    watched.stop();
    expect(watched.seen.slice(watched.dropped)).toEqual([
      "e2 e1 t1 s1 t2 t3",
      "e2 e1 t1 t2 t3 s1",
      "e2 e1 t1 s1 t2 t3",
    ]);
  });

  it("moves the row from the place it was dropped on to the old one for Undo, also when the views are told late", async () => {
    await outline();
    delayNotifications();
    await dragRow("t3", "e1", 0.1);
    await vi.waitFor(() => expect(rowIds()).toEqual(["e2", "t3", "e1", "t1", "s1", "t2"]));
    await new Promise((resolve) => setTimeout(resolve, 300));
    const watched = watch(() => rowIds().join(" "));
    await undo().click();
    await vi.waitFor(() => expect(rowIds()).toEqual(["e2", "e1", "t1", "s1", "t2", "t3"]));
    await new Promise((resolve) => setTimeout(resolve, 300));
    watched.stop();
    expect(watched.seen).toEqual(["e2 t3 e1 t1 s1 t2", "e2 e1 t1 s1 t2 t3"]);
  });

  it("restores the order for an item that was deleted meanwhile, with the core's message", async () => {
    const { shell } = await outline();
    shell.state.failNext.set(
      "core_execute:move_item",
      refuse({ kind: "not_found", entity: "item", id: "t3", message: "item t3 not found" }),
    );
    await dragRow("t3", "e1", 0.1);
    await expect.element(page.getByText("item t3 not found", { exact: false })).toBeInTheDocument();
    expect(rowIds()).toEqual(["e2", "e1", "t1", "s1", "t2", "t3"]);
  });

  it("does not start a drag of a row while an edit is on its way", async () => {
    const { shell } = await outline();
    const release = hold(shell, "core_execute:update_item");
    await dragBar("t1", 3);
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    await dragRow("t3", "e1", 0.1);
    await new Promise((resolve) => setTimeout(resolve, 150));
    expect(moves(shell)).toEqual([]);
    expect(rowIds()).toEqual(["e2", "e1", "t1", "s1", "t2", "t3"]);
    release();
    await expect.element(toast("Rescheduled KEEL-3")).toBeInTheDocument();
  });
});

describe("a read-only workspace", () => {
  it("has no handles on the bars and no drag of a bar or a row", async () => {
    const { shell } = await outline({ readOnly: true });
    await userEvent.hover(barOf("t1") as HTMLElement);
    expect(document.querySelectorAll(".gantt_task_drag")).toHaveLength(0);
    await dragBar("t1", 3);
    await dragRow("t3", "e1", 0.1);
    await new Promise((resolve) => setTimeout(resolve, 150));
    expect(shell.callsOf("core_execute")).toEqual([]);
    expect(daysOf("t1")).toBe("2026-12-03..2026-12-10");
    expect(rowIds()).toEqual(["e2", "e1", "t1", "s1", "t2", "t3"]);
  });

  it("has the handles of a writable workspace, which the other one has not", async () => {
    await outline();
    await userEvent.hover(barOf("t1") as HTMLElement);
    expect(document.querySelectorAll(".gantt_task_drag").length).toBeGreaterThan(0);
  });
});

describe("the keyboard", () => {
  const alt = (key: string) => `{Alt>}{${key}}{/Alt}`;
  const altShift = (key: string) => `{Alt>}{Shift>}{${key}}{/Shift}{/Alt}`;
  const announcer = () => document.querySelector("[data-testid=gantt-announcer]")?.textContent;

  it("moves a focused row's bar a day earlier or later with Alt and the left and right arrows, through the same command", async () => {
    const { shell } = await outline();
    rowOf("t1")?.focus();
    await userEvent.keyboard(alt("ArrowRight"));
    await vi.waitFor(() => expect(daysOf("t1")).toBe("2026-12-04..2026-12-11"));
    expect(updates(shell)).toEqual([update("t1", set("2026-12-04"), set("2026-12-11"))]);
    await expect.element(toast("Rescheduled KEEL-3")).toBeInTheDocument();
    await vi.waitFor(() => expect(announcer()).toContain("Design moved to"));
    // The focus is on the row, so the keys of the list go on working.
    await vi.waitFor(() => expect(document.activeElement).toBe(rowOf("t1")));
    await userEvent.keyboard(alt("ArrowLeft"));
    await userEvent.keyboard(alt("ArrowLeft"));
    await vi.waitFor(() => expect(daysOf("t1")).toBe("2026-12-02..2026-12-09"));
    expect(updates(shell).map((command) => (command as { start_date: unknown }).start_date)).toEqual([
      set("2026-12-04"),
      set("2026-12-03"),
      set("2026-12-02"),
    ]);
    await vi.waitFor(() => expect(document.activeElement).toBe(rowOf("t1")));
    await userEvent.keyboard("j");
    await vi.waitFor(() => expect(document.activeElement).toBe(rowOf("s1")));
  });

  it("moves the due date alone with Alt and Shift and the left and right arrows", async () => {
    const { shell } = await outline();
    rowOf("t1")?.focus();
    await userEvent.keyboard(altShift("ArrowRight"));
    await vi.waitFor(() => expect(daysOf("t1")).toBe("2026-12-03..2026-12-11"));
    expect(updates(shell)).toEqual([update("t1", keep, set("2026-12-11"))]);
    await vi.waitFor(() => expect(document.activeElement).toBe(rowOf("t1")));
    await userEvent.keyboard(altShift("ArrowLeft"));
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(2));
    expect(updates(shell)[1]).toEqual(update("t1", keep, set("2026-12-10")));
  });

  it("says why a key moves nothing: there is no due date, or it would go before the start", async () => {
    const { shell } = await outline();
    rowOf("e2")?.focus();
    await userEvent.keyboard(altShift("ArrowRight"));
    await vi.waitFor(() => expect(announcer()).toBe("Later stays where it is: it has no due date."));
    // "Later" has only a start date; "Sketch" would end before it starts.
    rowOf("s1")?.focus();
    for (let step = 0; step < 3; step += 1) await userEvent.keyboard(altShift("ArrowLeft"));
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(2));
    await userEvent.keyboard(altShift("ArrowLeft"));
    await vi.waitFor(() => expect(announcer()).toBe("Sketch stays where it is: it cannot end before it starts."));
    expect(updates(shell)).toHaveLength(2);
  });

  it("says that a key moves nothing in a read-only workspace", async () => {
    const { shell } = await outline({ readOnly: true });
    rowOf("t1")?.focus();
    await userEvent.keyboard(alt("ArrowRight"));
    await vi.waitFor(() => expect(announcer()).toBe("Design stays where it is: the workspace is read-only."));
    expect(shell.callsOf("core_execute")).toEqual([]);
  });

  it("puts the bar back and says so when the core refuses a key", async () => {
    const { shell } = await outline();
    shell.state.failNext.set(
      "core_execute:update_item",
      refuse({ kind: "validation", message: "invalid: item t1 is deleted" }),
    );
    rowOf("t1")?.focus();
    await userEvent.keyboard(alt("ArrowRight"));
    await vi.waitFor(() => expect(announcer()).toBe("Design was not moved. invalid: item t1 is deleted"));
    expect(daysOf("t1")).toBe("2026-12-03..2026-12-10");
  });

  it("does not say that a key moved nothing when it cannot be told whether it did", async () => {
    const { shell } = await outline();
    shell.state.writeFails.set("core_execute:update_item", "unknown");
    rowOf("t1")?.focus();
    await userEvent.keyboard(alt("ArrowRight"));
    await vi.waitFor(() =>
      expect(announcer()).toContain("It is not known whether Design was moved. storage: "),
    );
    await expect.element(toast("It is not known whether the change was made")).toBeInTheDocument();
    expect(toast("Could not reschedule KEEL-3").elements()).toHaveLength(0);
  });

  it("lists the keys under ? in the Gantt group", async () => {
    await outline();
    rowOf("t1")?.focus();
    await userEvent.keyboard("?");
    await expect.element(page.getByRole("dialog")).toBeInTheDocument();
    const section = document.querySelector("[role=dialog] section[aria-label=Gantt]") as HTMLElement;
    for (const [title, keys] of [
      ["Move the bar a day earlier", "Alt←"],
      ["Move the bar a day later", "Alt→"],
      ["Move the due date a day earlier", "AltShift←"],
      ["Move the due date a day later", "AltShift→"],
    ] as const) {
      const row = [...section.querySelectorAll<HTMLElement>("li")].find((entry) => entry.innerText.includes(title));
      expect(row, title).toBeDefined();
      expect(row?.innerText.replace(/\s+/g, ""), title).toContain(keys);
    }
  });
});

describe("keys pressed without waiting for the answer to the one before", () => {
  const alt = (key: string) => `{Alt>}{${key}}{/Alt}`;
  const altShift = (key: string) => `{Alt>}{Shift>}{${key}}{/Shift}{/Alt}`;
  const announcer = () => document.querySelector("[data-testid=gantt-announcer]")?.textContent;

  /** Runs `after` once the core has run an `UpdateItem`, as the core's own answer to it. */
  function afterUpdate(after: (id: string, count: number) => void) {
    const internals = (
      window as unknown as {
        __TAURI_INTERNALS__: { invoke: (command: string, args: unknown, options: unknown) => Promise<unknown> };
      }
    ).__TAURI_INTERNALS__;
    const invoke = internals.invoke;
    let count = 0;
    internals.invoke = async (command, args, options) => {
      const answer = await invoke(command, args, options);
      const edit = command === "core_execute" ? (args as { command: { type: string; id: string } }).command : null;
      if (edit?.type === "update_item") after(edit.id, (count += 1));
      return answer;
    };
  }

  it.each([
    ["Alt and the left arrow", alt("ArrowLeft"), [[set("2026-12-02"), set("2026-12-09")], [set("2026-12-01"), set("2026-12-08")]]],
    ["Alt and the right arrow", alt("ArrowRight"), [[set("2026-12-04"), set("2026-12-11")], [set("2026-12-05"), set("2026-12-12")]]],
    ["Alt, Shift and the left arrow", altShift("ArrowLeft"), [[keep, set("2026-12-09")], [keep, set("2026-12-08")]]],
    ["Alt, Shift and the right arrow", altShift("ArrowRight"), [[keep, set("2026-12-11")], [keep, set("2026-12-12")]]],
  ])("sends both changes, in order, for %s pressed twice while the first is on its way", async (_name, keys, expected) => {
    const { shell } = await outline();
    const release = hold(shell, "core_execute:update_item");
    rowOf("t1")?.focus();
    await userEvent.keyboard(keys + keys);
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    await new Promise((resolve) => setTimeout(resolve, 150));
    // The second key waits: nothing else is sent until the first is answered.
    expect(updates(shell)).toHaveLength(1);
    release();
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(2));
    expect(updates(shell)).toEqual(expected.map(([start, due]) => update("t1", start, due)));
  });

  it("plans the second key from the core's answer to the first, not from the days the bar was shown on", async () => {
    const { shell } = await outline();
    // The core makes the due date the 13th whatever it was asked for.
    afterUpdate((id, count) => {
      const item = shell.state.items.find((candidate) => candidate.id === id);
      if (item && count === 1) item.due_date = "2026-12-13";
    });
    const release = hold(shell, "core_execute:update_item");
    rowOf("t1")?.focus();
    await userEvent.keyboard(alt("ArrowRight") + alt("ArrowRight"));
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    release();
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(2));
    expect(updates(shell)[1]).toEqual(update("t1", set("2026-12-05"), set("2026-12-14")));
    await vi.waitFor(() => expect(daysOf("t1")).toBe("2026-12-05..2026-12-14"));
    await vi.waitFor(() => expect(announcer()).toContain("Design moved to"));
  });

  it("says that a key moves nothing when the key before it brought the due date to the start", async () => {
    const { shell } = await outline();
    const release = hold(shell, "core_execute:update_item");
    rowOf("s1")?.focus();
    // "Sketch" runs from the 4th to the 6th: two keys end it on the 4th, the third cannot.
    await userEvent.keyboard(altShift("ArrowLeft").repeat(3));
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    release();
    await vi.waitFor(() => expect(announcer()).toBe("Sketch stays where it is: it cannot end before it starts."));
    expect(updates(shell)).toHaveLength(2);
    expect(stored(shell, "s1")).toBe("2026-12-04..2026-12-04");
  });

  it("does not send the keys behind one the core refuses, and says so with the core's message", async () => {
    const { shell } = await outline();
    const release = hold(shell, "core_execute:update_item");
    shell.state.failNext.set(
      "core_execute:update_item",
      refuse({ kind: "validation", message: "invalid: item t1 is deleted" }),
    );
    rowOf("t1")?.focus();
    await userEvent.keyboard(alt("ArrowRight") + alt("ArrowRight"));
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    release();
    await vi.waitFor(() =>
      expect(announcer()).toBe("Design was not moved. invalid: item t1 is deleted. The key pressed after it was not sent."),
    );
    await new Promise((resolve) => setTimeout(resolve, 150));
    expect(updates(shell)).toHaveLength(1);
    expect(daysOf("t1")).toBe("2026-12-03..2026-12-10");
  });

  it("says that an item is no longer there when the core removed it after the key before", async () => {
    const { shell } = await outline();
    afterUpdate((id) => {
      const item = shell.state.items.find((candidate) => candidate.id === id);
      if (item) item.tombstone = { deleted_at: 1, deleted_by: "u1" };
    });
    const release = hold(shell, "core_execute:update_item");
    rowOf("t1")?.focus();
    await userEvent.keyboard(alt("ArrowRight") + alt("ArrowRight"));
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    release();
    await vi.waitFor(() => expect(announcer()).toBe("Design was not moved: it is no longer on the chart."));
    expect(updates(shell)).toHaveLength(1);
  });

  it("sends a key pressed while a dragged bar's change is on its way after the answer to it", async () => {
    const { shell } = await outline();
    const release = hold(shell, "core_execute:update_item");
    await dragBar("t1", 3);
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    rowOf("t1")?.focus();
    await userEvent.keyboard(alt("ArrowRight"));
    await new Promise((resolve) => setTimeout(resolve, 150));
    expect(updates(shell)).toHaveLength(1);
    release();
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(2));
    expect(updates(shell)).toEqual([
      update("t1", set("2026-12-06"), set("2026-12-13")),
      update("t1", set("2026-12-07"), set("2026-12-14")),
    ]);
    await vi.waitFor(() => expect(daysOf("t1")).toBe("2026-12-07..2026-12-14"));
  });

  it("does not pick up a drag of a bar while a key is waiting for its turn", async () => {
    const { shell } = await outline();
    const release = hold(shell, "core_execute:update_item");
    rowOf("t1")?.focus();
    await userEvent.keyboard(alt("ArrowRight") + alt("ArrowRight"));
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    await dragBar("t2", 2);
    await new Promise((resolve) => setTimeout(resolve, 150));
    expect(updates(shell)).toHaveLength(1);
    release();
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(2));
    expect(updates(shell).map((command) => (command as { id: string }).id)).toEqual(["t1", "t1"]);
  });

  const retry = () => page.getByRole("button", { name: "Retry", exact: true });

  it("stops the keys behind an edit whose items could not be read, keeps it drawn and undoable, and plans the next key from the items a retry reads", async () => {
    const { shell } = await outline();
    const reads = failReads();
    const release = hold(shell, "core_execute:update_item");
    rowOf("t1")?.focus();
    await userEvent.keyboard(alt("ArrowRight") + alt("ArrowRight"));
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    reads.on();
    release();
    await vi.waitFor(() =>
      expect(announcer()).toContain(
        ", but the chart could not be refreshed. storage: the index is busy. The key pressed after it was not sent.",
      ),
    );
    await new Promise((resolve) => setTimeout(resolve, 150));
    // The edit is made once and still drawn; the key behind it was not planned from the old days.
    expect(updates(shell)).toEqual([update("t1", set("2026-12-04"), set("2026-12-11"))]);
    expect(daysOf("t1")).toBe("2026-12-04..2026-12-11");
    await expect.element(page.getByRole("button", { name: "Undo", exact: true })).toBeInTheDocument();
    await expect.element(retry()).toBeInTheDocument();

    reads.off();
    await retry().click();
    await vi.waitFor(() => expect(retry().elements()).toHaveLength(0));
    await vi.waitFor(() => expect(daysOf("t1")).toBe("2026-12-04..2026-12-11"));
    rowOf("t1")?.focus();
    await userEvent.keyboard(alt("ArrowRight"));
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(2));
    expect(updates(shell)[1]).toEqual(update("t1", set("2026-12-05"), set("2026-12-12")));
  });

  it.each([
    ["a bar", () => dragBar("t2", 2), updates],
    ["a row", () => dragRow("t3", "e1", 0.1), moves],
  ] as const)("picks up no drag of %s until the items of an edit that could not be read have been", async (_what, drag, sent) => {
    const { shell } = await outline();
    const reads = failReads();
    reads.on();
    rowOf("t1")?.focus();
    await userEvent.keyboard(alt("ArrowRight"));
    await expect.element(retry()).toBeInTheDocument();
    const before = sent(shell).length;
    const rows = rowIds();
    const notRefreshed = page.getByText("The timeline could not be refreshed", { exact: true });
    await expect.element(notRefreshed).toBeInTheDocument();
    await drag();
    await new Promise((resolve) => setTimeout(resolve, 150));
    expect(sent(shell)).toHaveLength(before);
    expect(rowIds()).toEqual(rows);
    expect(daysOf("t1")).toBe("2026-12-04..2026-12-11");
    expect(daysOf("t2")).toBe("2026-12-12..2026-12-12");

    reads.off();
    await retry().click();
    // A drag is picked up once the reads have been repeated.
    await vi.waitFor(() => expect(notRefreshed.elements()).toHaveLength(0));
    await drag();
    await vi.waitFor(() => expect(sent(shell)).toHaveLength(before + 1));
  });

  it("draws what the core holds after an Undo of an edit whose items could not be read", async () => {
    const { shell } = await outline();
    const reads = failReads();
    const release = hold(shell, "core_execute:update_item");
    rowOf("t1")?.focus();
    await userEvent.keyboard(alt("ArrowRight"));
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    reads.on();
    release();
    await expect.element(retry()).toBeInTheDocument();
    await vi.waitFor(() => expect(daysOf("t1")).toBe("2026-12-04..2026-12-11"));

    // The error toast covers the toast's Undo button, so the shortcut takes the edit back.
    reads.off();
    await userEvent.keyboard("{Control>}z{/Control}");
    await vi.waitFor(() => expect(daysOf("t1")).toBe("2026-12-03..2026-12-10"));
  });

  it("draws what the core holds after an Undo of an edit after which only the dependencies could not be read", async () => {
    await outline();
    const reads = failReads("list_dependencies");
    reads.on();
    rowOf("t1")?.focus();
    await userEvent.keyboard(alt("ArrowRight"));
    await expect.element(retry()).toBeInTheDocument();
    expect(daysOf("t1")).toBe("2026-12-04..2026-12-11");

    await userEvent.keyboard("{Control>}z{/Control}");
    await vi.waitFor(() => expect(daysOf("t1")).toBe("2026-12-03..2026-12-10"));
  });

  it("reads the items before it plans a key pressed after an edit whose items could not be read, and says why when it cannot", async () => {
    const { shell } = await outline();
    const reads = failReads();
    const release = hold(shell, "core_execute:update_item");
    rowOf("t1")?.focus();
    await userEvent.keyboard(alt("ArrowRight"));
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    reads.on();
    release();
    await expect.element(retry()).toBeInTheDocument();

    rowOf("t1")?.focus();
    await userEvent.keyboard(alt("ArrowRight"));
    await vi.waitFor(() =>
      expect(announcer()).toBe(
        "Design was not moved: the chart could not be refreshed after the edit before. storage: the index is busy",
      ),
    );
    await new Promise((resolve) => setTimeout(resolve, 150));
    expect(updates(shell)).toHaveLength(1);

    // With the items readable again the same key reads them first and moves the bar once more.
    reads.off();
    rowOf("t1")?.focus();
    await userEvent.keyboard(alt("ArrowRight"));
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(2));
    expect(updates(shell)[1]).toEqual(update("t1", set("2026-12-05"), set("2026-12-12")));
    await vi.waitFor(() => expect(daysOf("t1")).toBe("2026-12-05..2026-12-12"));
  });

  it("does not send the keys that wait when the chart goes away", async () => {
    const { shell } = await outline();
    const release = hold(shell, "core_execute:update_item");
    rowOf("t1")?.focus();
    await userEvent.keyboard(alt("ArrowRight") + alt("ArrowRight"));
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    await cleanup();
    release();
    await new Promise((resolve) => setTimeout(resolve, 150));
    expect(updates(shell)).toHaveLength(1);
  });
});

describe("the item panel", () => {
  it("gives the focus back to the row of the item whose bar opened it when it is closed with Esc, and the keys of the rows go on", async () => {
    const { router } = await outline();
    await userEvent.click(barOf("t1") as HTMLElement);
    await vi.waitFor(() => expect(router.state.location.search).toMatchObject({ item: "t1" }));
    await expect.element(page.getByRole("dialog")).toBeInTheDocument();
    await userEvent.keyboard("{Escape}");
    await vi.waitFor(() => expect(router.state.location.search.item).toBeUndefined());
    await vi.waitFor(() => expect(document.activeElement).toBe(rowOf("t1")));
    await userEvent.keyboard("j");
    await vi.waitFor(() => expect(document.activeElement).toBe(rowOf("s1")));
  });
});

describe("the mock core, which the tests above run against", () => {
  it("answers a date edit as the core does: an unknown or deleted item and a due date before the start are refused", async () => {
    const { shell } = await outline();
    const edit = (id: string, start: unknown, due: unknown) =>
      execute({ type: "update_item", id, start_date: start, due_date: due } as never);
    await expect(edit("nobody", keep, set("2026-12-20"))).rejects.toMatchObject({ message: "item nobody not found" });
    const gone = shell.state.items.find((item) => item.id === "t2");
    if (gone) gone.tombstone = { deleted_at: 1, deleted_by: "u1" };
    await expect(edit("t2", keep, set("2026-12-20"))).rejects.toMatchObject({
      message: "invalid: item t2 is deleted",
    });
    await expect(edit("t1", keep, set("2026-12-01"))).rejects.toMatchObject({
      message: "invalid: the due date 2026-12-01 is before the start date 2026-12-03",
    });
    expect(stored(shell, "t1")).toBe("2026-12-03..2026-12-10");
    // An edit that changes nothing has no inverse; one that changes a date has the one that puts it back.
    expect((await edit("t1", keep, keep)).inverse).toBeNull();
    expect((await edit("t1", keep, set("2026-12-11"))).inverse).toEqual(restore("t1", keep, set("2026-12-10")));
  });
});
