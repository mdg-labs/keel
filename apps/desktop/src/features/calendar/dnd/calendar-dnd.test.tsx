// Chips are dropped on the day cells the stylesheet lays out, so the tests fix the viewport.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { dependency } from "@/features/item-detail/dependencies/test-seed";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { setViewport } from "@/test/viewport";
import { installMockCore, node, person, refuse, workflow } from "@/test/mock-core";
import { dayText } from "../calendar-days";
import { emulateDatePredicates } from "../test-core";

type Shell = ReturnType<typeof installMockCore>;

const TODO = "s-todo";

/** Wednesday 16 December 2026, the day the clock stands on. */
const NOW = new Date(2026, 11, 16, 12, 0, 0);

/** A shell with the project `p1` and the items of these tests, whose dates the mock core stores as the core does. */
function seed(options: { readOnly?: boolean } = {}) {
  const shell = installMockCore(options);
  emulateDatePredicates();
  const project = node("p1", "project", "KEEL", "Keel");
  project.workflow = "w1";
  shell.state.projects.push(project);
  shell.state.workflows.push(
    workflow("w1", [{ id: TODO, name: "To do", category: "todo", color: "#6b7280" }]),
  );
  shell.state.people.push(person("u1", "Ada Lovelace"));
  task(shell, "i1", "Due only", { due: "2026-12-10" });
  task(shell, "i2", "Span", { start: "2026-12-08", due: "2026-12-11" });
  task(shell, "i3", "Start only", { start: "2026-12-03" });
  task(shell, "i4", "Across weeks", { start: "2026-12-10", due: "2026-12-16" });
  return shell;
}

let ranked = 0;

function task(shell: Shell, id: string, title: string, dates: { start?: string; due?: string }) {
  ranked += 1;
  const item = node(id, "task", `KEEL-${id.slice(1)}`, title);
  item.status = TODO;
  item.start_date = dates.start ?? null;
  item.due_date = dates.due ?? null;
  item.rank = String(ranked);
  shell.state.items.push(item);
}

const cell = (day: string) => document.querySelector<HTMLElement>(`[data-day="${day}"]`) as HTMLElement;

/** The accessible name of a chip is its title, then its status and "overdue", joined by commas. */
const named = (title: string) => new RegExp(`^${title.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}(,|$)`);

/** The chips of an item: more than one for a bar that breaks over weeks. */
const chipsOf = (title: string) =>
  [...document.querySelectorAll<HTMLElement>("[data-slot=calendar-chip]")].filter(
    (chip) => chip.getAttribute("aria-label")?.split(", ")[0] === title,
  );
const chip = (title: string) => chipsOf(title)[0] as HTMLElement;
const dayOf = (element: Element | undefined) =>
  element?.closest<HTMLElement>("[data-day]")?.dataset.day ?? null;
/** The day cell the (first) chip of an item is drawn in. */
const chipDay = (title: string) => dayOf(chipsOf(title)[0]);
const handle = (title: string, edge: "start" | "due", from = chip(title)) =>
  from.querySelector<HTMLElement>(`[data-slot=calendar-chip-handle][data-edge=${edge}]`) as HTMLElement;
const announcer = () => document.querySelector("[data-testid=calendar-announcer]")?.textContent;

type Point = { x: number; y: number };

function centre(element: Element): Point {
  const rect = element.getBoundingClientRect();
  return { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 };
}

/** A point in the day cell, `fraction` of its height from the top, where a chip of a line is not. */
function inDay(day: string, fraction = 0.8): Point {
  const rect = cell(day).getBoundingClientRect();
  return { x: rect.left + rect.width / 2, y: rect.top + rect.height * fraction };
}

function fire(target: EventTarget, type: string, at: Point) {
  target.dispatchEvent(
    new PointerEvent(type, {
      bubbles: true,
      cancelable: true,
      composed: true,
      clientX: at.x,
      clientY: at.y,
      pointerId: 1,
      pointerType: "mouse",
      isPrimary: true,
      button: 0,
      buttons: type === "pointerup" ? 0 : 1,
    }),
  );
}

/** Lets the library measure and render what the last event changed. */
function settle() {
  return new Promise<void>((resolve) => {
    requestAnimationFrame(() => setTimeout(resolve, 40));
  });
}

/**
 * Presses `target` at `start`, moves along `path` one point at a time (the first move is past the
 * distance that tells a drag from a click), and lets go at the last point when `release` is set.
 */
async function drag(target: Element, start: Point, path: Point[], release = true) {
  fire(target, "pointerdown", start);
  fire(document, "pointermove", { x: start.x + 8, y: start.y });
  await settle();
  for (const point of path) {
    fire(document, "pointermove", point);
    await settle();
  }
  if (release) {
    fire(document, "pointerup", path[path.length - 1] as Point);
    await settle();
  }
}

/** Picks a chip up where its centre is and puts it down in the day `to`. */
function moveChip(title: string, to: string, release = true) {
  const from = chip(title);
  return drag(from, centre(from), [inDay(to)], release);
}

/** Picks the chip up by the day `by` of a bar. */
function moveBar(title: string, by: string, to: string) {
  const from = chip(title);
  const at = { x: centre(cell(by)).x, y: centre(from).y };
  return drag(from, at, [inDay(to)]);
}

/** Drags one end of a span to the day `to`. */
function dragEdge(title: string, edge: "start" | "due", to: string, from = chip(title)) {
  const grip = handle(title, edge, from);
  return drag(grip, centre(grip), [inDay(to)]);
}

const updates = (shell: Shell) =>
  shell.callsOf("core_execute:update_item").map((call) => (call.payload as { command: unknown }).command);

const update = (id: string, start: unknown, due: unknown) => ({
  type: "update_item",
  id,
  start_date: start,
  due_date: due,
});
const keep = { type: "keep" };
const set = (value: string) => ({ type: "set", value });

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

/** Writes down the day the chip of an item is on after every change of the page. */
function watchDay(title: string) {
  const days: (string | null)[] = [];
  const read = () => {
    const day = chipDay(title);
    if (days[days.length - 1] !== day) days.push(day);
  };
  read();
  const observer = new MutationObserver(read);
  observer.observe(document.body, { subtree: true, childList: true, attributes: true });
  return { days, stop: () => observer.disconnect() };
}

/** Lets a drop or a key that must not send anything have its chance to. */
const quiet = () => new Promise((resolve) => setTimeout(resolve, 150));

const alt = (key: string) => `{Alt>}{${key}}{/Alt}`;
const altShift = (key: string) => `{Alt>}{Shift>}{${key}}{/Shift}{/Alt}`;

async function ready(path = "/projects/p1/calendar") {
  const rendered = await renderApp(path);
  await expect.element(page.getByRole("button", { name: named("Due only") })).toBeInTheDocument();
  await vi.waitFor(() => expect(chipsOf("Span")).toHaveLength(1));
  return rendered;
}

beforeEach(async () => {
  ranked = 0;
  await page.viewport(1280, 800);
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
  document.documentElement.classList.remove("dark");
});

describe("moving a chip", () => {
  it("puts an item with one date on the day it is dropped on, in one UpdateItem, and offers Undo", async () => {
    const shell = seed();
    await ready();
    expect(chipDay("Due only")).toBe("2026-12-10");

    await moveChip("Due only", "2026-12-15");
    await vi.waitFor(() => expect(chipDay("Due only")).toBe("2026-12-15"));
    expect(updates(shell)).toEqual([update("i1", keep, set("2026-12-15"))]);
    expect(shell.state.items.find((item) => item.id === "i1")?.due_date).toBe("2026-12-15");
    await expect.element(page.getByText("Rescheduled KEEL-1", { exact: true })).toBeInTheDocument();

    await page.getByRole("button", { name: "Undo", exact: true }).click();
    await vi.waitFor(() => expect(chipDay("Due only")).toBe("2026-12-10"));
    expect(updates(shell)).toEqual([
      update("i1", keep, set("2026-12-15")),
      { ...update("i1", keep, set("2026-12-10")), title: null, priority: keep },
    ]);
  });

  it("moves both dates of a span by the days between where it was picked up and where it is dropped", async () => {
    const shell = seed();
    await ready();
    expect(chipDay("Span")).toBe("2026-12-08");

    // Picked up by its second day, the 9th, and put on the 12th: three days later.
    await moveBar("Span", "2026-12-09", "2026-12-12");
    await vi.waitFor(() => expect(chipDay("Span")).toBe("2026-12-11"));
    expect(updates(shell)).toEqual([update("i2", set("2026-12-11"), set("2026-12-14"))]);
  });

  it("moves the one date of an item that has a start date only", async () => {
    const shell = seed();
    await ready();
    await moveChip("Start only", "2026-12-01");
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    expect(updates(shell)).toEqual([update("i3", set("2026-12-01"), keep)]);
  });

  it("outlines the day under it while it is dragged, shows the chip's place as a dashed outline, and lifts a copy", async () => {
    seed();
    await ready();
    const from = chip("Due only");
    await drag(from, centre(from), [inDay("2026-12-14")], false);
    expect(document.querySelectorAll("[data-drop-target]")).toHaveLength(1);
    const outlined = cell("2026-12-14");
    expect(outlined.hasAttribute("data-drop-target")).toBe(true);
    expect(getComputedStyle(outlined).boxShadow).toContain("inset");
    expect(from.getAttribute("data-dragging")).toBe("true");
    expect(getComputedStyle(from).borderStyle).toBe("dashed");
    const lifted = document.querySelector("[data-slot=calendar-lifted-chip]");
    expect(lifted?.textContent).toContain("Due only");
    expect(getComputedStyle(lifted?.firstElementChild as Element).rotate).toBe("2deg");

    await userEvent.keyboard("{Escape}");
    await vi.waitFor(() => expect(document.querySelectorAll("[data-drop-target]")).toHaveLength(0));
  });

  it("works in the dark theme", async () => {
    document.documentElement.classList.add("dark");
    const shell = seed();
    await ready();
    await moveChip("Due only", "2026-12-15");
    await vi.waitFor(() => expect(updates(shell)).toEqual([update("i1", keep, set("2026-12-15"))]));
    await vi.waitFor(() => expect(chipDay("Due only")).toBe("2026-12-15"));
  });

  it("moves a bar that breaks over two weeks from either of its chips", async () => {
    const shell = seed();
    await ready();
    expect(chipsOf("Across weeks")).toHaveLength(2);
    const [, second] = chipsOf("Across weeks") as [HTMLElement, HTMLElement];
    // The 15th is under the second chip whichever day the week starts on; it goes to the 23rd, eight days later.
    const by = { x: centre(cell("2026-12-15")).x, y: centre(second).y };
    await drag(second, by, [inDay("2026-12-23")]);
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    expect(updates(shell)).toEqual([update("i4", set("2026-12-18"), set("2026-12-24"))]);
  });
});

describe("a calendar that scrolls during a drag", () => {
  /** The day cell at a point of the window, as the browser lays it out now. The week rows are 96 px high at this height of the window. */
  const dayUnder = (at: Point) =>
    document.elementsFromPoint(at.x, at.y).find((element) => element.matches("[data-slot=calendar-day]"))
      ?.getAttribute("data-day");

  async function scrolled() {
    await setViewport(1280, 480);
    const shell = seed();
    // A week of the month layout is 96 px high at least, so the chips of the busiest week do not all fit: these two do.
    await renderApp("/projects/p1/calendar");
    await expect.element(page.getByRole("button", { name: named("Start only") })).toBeInTheDocument();
    await vi.waitFor(() => expect(chipsOf("Span")).toHaveLength(1));
    const grid = document.querySelector<HTMLElement>("[role=grid]") as HTMLElement;
    expect(grid.scrollHeight - grid.clientHeight).toBeGreaterThan(SCROLL);
    // Midway down the calendar, away from its edges, which the library scrolls the calendar from.
    const rect = grid.getBoundingClientRect();
    const at = { x: centre(cell("2026-12-09")).x, y: rect.top + rect.height / 2 };
    return { shell, grid, at };
  }

  /** More than a week row, so the day under a pointer that stays is another one. */
  const SCROLL = 100;

  it("outlines and drops a chip on the day under the pointer, not under where the press began moved by the drag", async () => {
    const { shell, grid, at } = await scrolled();
    const from = chip("Start only");
    const before = dayUnder(at) as string;
    await drag(from, centre(from), [at], false);
    await vi.waitFor(() => expect(cell(before).hasAttribute("data-drop-target")).toBe(true));

    grid.scrollTop += SCROLL;
    await settle();
    const under = dayUnder(at);
    expect(under).not.toBe(before);
    await vi.waitFor(() => expect(cell(under as string).hasAttribute("data-drop-target")).toBe(true));
    expect(document.querySelectorAll("[data-drop-target]")).toHaveLength(1);

    fire(document, "pointerup", at);
    await settle();
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    expect(updates(shell)).toEqual([update("i3", set(under as string), keep)]);
  });

  it("puts a resized edge on the day under the pointer after the calendar scrolled", async () => {
    const { shell, grid, at } = await scrolled();
    const grip = handle("Span", "due");
    const before = dayUnder(at) as string;
    await drag(grip, centre(grip), [at], false);
    await vi.waitFor(() => expect(cell(before).hasAttribute("data-drop-target")).toBe(true));
    grid.scrollTop += SCROLL;
    await settle();
    const under = dayUnder(at);
    expect(under).not.toBe(before);
    await vi.waitFor(() => expect(cell(under as string).hasAttribute("data-drop-target")).toBe(true));

    fire(document, "pointerup", at);
    await settle();
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    expect(updates(shell)).toEqual([update("i2", keep, set(under as string))]);
  });
});

describe("resizing a span", () => {
  it("puts the start date on the day its handle is dropped on and leaves the due date alone", async () => {
    const shell = seed();
    await ready();
    await dragEdge("Span", "start", "2026-12-07");
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    expect(updates(shell)).toEqual([update("i2", set("2026-12-07"), keep)]);
    await vi.waitFor(() => expect(chipDay("Span")).toBe("2026-12-07"));
  });

  it("puts the due date on the day its handle is dropped on and leaves the start date alone", async () => {
    const shell = seed();
    await ready();
    await dragEdge("Span", "due", "2026-12-13");
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    expect(updates(shell)).toEqual([update("i2", keep, set("2026-12-13"))]);
  });

  it("stops an edge at the other one: the start never goes past the due date", async () => {
    const shell = seed();
    await ready();
    await dragEdge("Span", "start", "2026-12-14");
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    expect(updates(shell)).toEqual([update("i2", set("2026-12-11"), keep)]);
    expect(shell.state.items.find((item) => item.id === "i2")).toMatchObject({
      start_date: "2026-12-11",
      due_date: "2026-12-11",
    });
  });

  it("stops the due date at the start date", async () => {
    const shell = seed();
    await ready();
    await dragEdge("Span", "due", "2026-12-02");
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    expect(updates(shell)).toEqual([update("i2", keep, set("2026-12-08"))]);
  });

  it("has a handle at each end of a span, shown on hover and on keyboard focus, and none on a chip with one date", async () => {
    seed();
    await ready();
    const grips = [handle("Span", "start"), handle("Span", "due")];
    for (const grip of grips) {
      expect(grip.getBoundingClientRect().width).toBe(6);
      expect(getComputedStyle(grip).cursor).toBe("ew-resize");
      expect(getComputedStyle(grip).opacity).toBe("0");
      // Not a control of its own: the keys do the same, and a hidden element is never in the tab order.
      expect(grip.getAttribute("aria-hidden")).toBe("true");
      expect(grip.hasAttribute("tabindex")).toBe(false);
    }
    expect(chip("Due only").querySelector("[data-slot=calendar-chip-handle]")).toBeNull();
    expect(chip("Start only").querySelector("[data-slot=calendar-chip-handle]")).toBeNull();

    await userEvent.hover(chip("Span"));
    await vi.waitFor(() => expect(getComputedStyle(grips[0] as Element).opacity).toBe("1"));
    expect(getComputedStyle(grips[1] as Element).opacity).toBe("1");
    await userEvent.unhover(chip("Span"));
    await vi.waitFor(() => expect(getComputedStyle(grips[0] as Element).opacity).toBe("0"));

    // Shift and Tab from the one tab stop of the days reaches the last chip before it, which is a span's last.
    cell("2026-12-16").focus();
    await userEvent.tab({ shift: true });
    const focused = document.activeElement as HTMLElement;
    expect(focused.matches("[data-slot=calendar-chip]")).toBe(true);
    expect(focused.getAttribute("aria-label")).toBe("Across weeks, To do");
    const own = handle("Across weeks", "due", focused);
    await vi.waitFor(() => expect(getComputedStyle(own).opacity).toBe("1"));
  });

  it("shows the start handle on the first chip of a bar that breaks over weeks and the due handle on the last", async () => {
    const shell = seed();
    await ready();
    const [first, second] = chipsOf("Across weeks") as [HTMLElement, HTMLElement];
    expect(handle("Across weeks", "start", first)).not.toBeNull();
    expect(handle("Across weeks", "due", first)).toBeNull();
    expect(handle("Across weeks", "start", second)).toBeNull();
    expect(handle("Across weeks", "due", second)).not.toBeNull();

    await dragEdge("Across weeks", "due", "2026-12-18", second);
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    expect(updates(shell)).toEqual([update("i4", keep, set("2026-12-18"))]);
  });

  it.each([
    ["month", "/projects/p1/calendar"],
    ["week", "/projects/p1/calendar?layout=week&date=2026-12-09"],
  ])("works on a span edge in the %s layout", async (_layout, path) => {
    const shell = seed();
    await ready(path);
    await dragEdge("Span", "due", "2026-12-12");
    await vi.waitFor(() => expect(updates(shell)).toEqual([update("i2", keep, set("2026-12-12"))]));
    // The 7th is in the week of the 9th whichever day the week starts on.
    await dragEdge("Span", "start", "2026-12-07");
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(2));
    expect(updates(shell)[1]).toEqual(update("i2", set("2026-12-07"), keep));
  });
});

describe("a drag that sends nothing", () => {
  it("does nothing when it ends on the day it started on", async () => {
    const shell = seed();
    await ready();
    const from = chip("Due only");
    await drag(from, centre(from), [inDay("2026-12-10", 0.9)]);
    await quiet();
    expect(updates(shell)).toEqual([]);
    expect(chipDay("Due only")).toBe("2026-12-10");
    expect(page.getByText("Rescheduled", { exact: false }).elements()).toHaveLength(0);
  });

  it("does nothing for a bar dropped where it was picked up, whichever of its days it was picked up by", async () => {
    const shell = seed();
    await ready();
    await moveBar("Span", "2026-12-10", "2026-12-10");
    await quiet();
    expect(updates(shell)).toEqual([]);
  });

  it("does nothing for an edge dropped on its own day or put against the other edge's limit", async () => {
    const shell = seed();
    await ready();
    await dragEdge("Span", "start", "2026-12-08");
    await dragEdge("Span", "due", "2026-12-11");
    await quiet();
    expect(updates(shell)).toEqual([]);
  });

  it("is cancelled with Escape: no command, the chip stays, no day is outlined", async () => {
    const shell = seed();
    await ready();
    await moveChip("Due only", "2026-12-15", false);
    expect(document.querySelectorAll("[data-drop-target]")).toHaveLength(1);
    await userEvent.keyboard("{Escape}");
    await settle();
    // A press that is let go after the cancel is not a drop.
    fire(document, "pointerup", inDay("2026-12-15"));
    await quiet();
    expect(updates(shell)).toEqual([]);
    expect(chipDay("Due only")).toBe("2026-12-10");
    expect(document.querySelectorAll("[data-drop-target]")).toHaveLength(0);
    expect(document.querySelector("[data-slot=calendar-lifted-chip]")).toBeNull();
    expect(chip("Due only").hasAttribute("data-dragging")).toBe(false);
  });

  it("is cancelled for an edge with Escape too", async () => {
    const shell = seed();
    await ready();
    const grip = handle("Span", "due");
    await drag(grip, centre(grip), [inDay("2026-12-14")], false);
    await userEvent.keyboard("{Escape}");
    await settle();
    await quiet();
    expect(updates(shell)).toEqual([]);
  });

  it("does nothing for a drop outside the days", async () => {
    const shell = seed();
    await ready();
    const header = document.querySelector<HTMLElement>("[role=columnheader]") as HTMLElement;
    await drag(chip("Due only"), centre(chip("Due only")), [centre(header)]);
    await quiet();
    expect(updates(shell)).toEqual([]);
    expect(chipDay("Due only")).toBe("2026-12-10");
  });

  it("opens the item on a click, not a drag", async () => {
    const shell = seed();
    const { router } = await ready();
    await chip("Due only").click();
    await vi.waitFor(() => expect(router.state.location.search).toMatchObject({ item: "i1" }));
    expect(updates(shell)).toEqual([]);
  });
});

describe("a refused change", () => {
  it("puts the chip back and shows the core's message, and no frame shows the new day once the refusal is in", async () => {
    const shell = seed();
    await ready();
    const release = hold(shell, "core_execute:update_item");
    const watched = watchDay("Due only");
    await moveChip("Due only", "2026-12-15");
    // While the change is on its way the chip is drawn where it is dropped.
    await vi.waitFor(() => expect(chipDay("Due only")).toBe("2026-12-15"));
    shell.state.failNext.set(
      "core_execute:update_item",
      refuse({ kind: "validation", message: "invalid: item i1 is deleted" }),
    );
    const before = watched.days.length;
    release();
    await expect.element(page.getByText("invalid: item i1 is deleted", { exact: false })).toBeInTheDocument();
    await expect
      .element(page.getByText("Could not reschedule KEEL-1", { exact: true }))
      .toBeInTheDocument();
    watched.stop();
    expect(chipDay("Due only")).toBe("2026-12-10");
    // After the answer the chip went back once and never to the new day again.
    expect(watched.days.slice(before)).toEqual(["2026-12-10"]);
    expect(shell.state.items.find((item) => item.id === "i1")?.due_date).toBe("2026-12-10");
    expect(page.getByRole("button", { name: "Undo", exact: true }).elements()).toHaveLength(0);
  });

  it("does not say that a drop or a key failed when it cannot be told whether it was made", async () => {
    const shell = seed();
    await ready();
    shell.state.writeFails.set("core_execute:update_item", "unknown");
    await moveChip("Due only", "2026-12-15");
    await expect
      .element(page.getByText("It is not known whether the change was made", { exact: true }))
      .toBeInTheDocument();
    expect(page.getByText("Could not reschedule KEEL-1", { exact: true }).elements()).toHaveLength(0);
    await vi.waitFor(() => expect(chipDay("Due only")).toBe("2026-12-15"));

    shell.state.writeFails.set("core_execute:update_item", "unknown");
    chip("Due only").focus();
    await userEvent.keyboard(alt("ArrowRight"));
    await vi.waitFor(() =>
      expect(announcer()).toContain("It is not known whether Due only was moved. storage: "),
    );
  });

  it("refuses an item that was deleted meanwhile with the core's message, and puts the chip back", async () => {
    const shell = seed();
    await ready();
    const gone = shell.state.items.find((item) => item.id === "i1");
    if (gone) gone.tombstone = { deleted_at: 1, deleted_by: "u1" };
    await moveChip("Due only", "2026-12-15");
    await expect.element(page.getByText("invalid: item i1 is deleted", { exact: false })).toBeInTheDocument();
    expect(chipDay("Due only")).toBe("2026-12-10");
    expect(shell.state.items.find((item) => item.id === "i1")?.due_date).toBe("2026-12-10");
  });

  it("puts an edge back and shows the core's message", async () => {
    const shell = seed();
    await ready();
    shell.state.failNext.set(
      "core_execute:update_item",
      refuse({ kind: "validation", message: "invalid: the title is too long" }),
    );
    await dragEdge("Span", "due", "2026-12-14");
    await expect.element(page.getByText("invalid: the title is too long", { exact: false })).toBeInTheDocument();
    expect(chipsOf("Span")).toHaveLength(1);
    expect(chip("Span").getBoundingClientRect().width).toBeLessThan(
      cell("2026-12-08").getBoundingClientRect().width * 4.5,
    );
  });

  it("keeps the chip on its new day with no frame on the old one once the change is answered", async () => {
    const shell = seed();
    await ready();
    const release = hold(shell, "core_execute:update_item");
    await moveChip("Due only", "2026-12-15");
    await vi.waitFor(() => expect(chipDay("Due only")).toBe("2026-12-15"));
    const watched = watchDay("Due only");
    release();
    await expect.element(page.getByText("Rescheduled KEEL-1", { exact: true })).toBeInTheDocument();
    await quiet();
    watched.stop();
    expect(new Set(watched.days)).toEqual(new Set(["2026-12-15"]));
  });

  it("sends one change at a time: a second drag while one is on its way is not picked up", async () => {
    const shell = seed();
    await ready();
    const release = hold(shell, "core_execute:update_item");
    await moveChip("Due only", "2026-12-15");
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    await moveChip("Start only", "2026-12-01");
    expect(updates(shell)).toHaveLength(1);
    release();
    await expect.element(page.getByText("Rescheduled KEEL-1", { exact: true })).toBeInTheDocument();
  });

  it("works from the item as the core has it when it changed during the drag", async () => {
    const shell = seed();
    await ready();
    const from = chip("Span");
    const at = { x: centre(cell("2026-12-09")).x, y: centre(from).y };
    await drag(from, at, [inDay("2026-12-10")], false);
    // Another client moved the span a day earlier while it was in the hand.
    const stored = shell.state.items.find((item) => item.id === "i2");
    if (stored) Object.assign(stored, { start_date: "2026-12-07", due_date: "2026-12-10" });
    await shell.emitChange([{ type: "item", id: "i2" }]);
    await vi.waitFor(() => expect(chipDay("Span")).toBe("2026-12-07"));
    fire(document, "pointerup", inDay("2026-12-10"));
    await settle();
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    // One day later than where the core has it now, not than where it was picked up.
    expect(updates(shell)).toEqual([update("i2", set("2026-12-08"), set("2026-12-11"))]);
  });
});

describe("a read-only workspace", () => {
  it("has no handles and no drag", async () => {
    const shell = seed({ readOnly: true });
    await ready();
    await vi.waitFor(() => expect(chipsOf("Span")).toHaveLength(1));
    expect(document.querySelectorAll("[data-slot=calendar-chip-handle]")).toHaveLength(0);
    await moveChip("Due only", "2026-12-15");
    await quiet();
    expect(updates(shell)).toEqual([]);
    expect(chipDay("Due only")).toBe("2026-12-10");
    expect(document.querySelector("[data-slot=calendar-lifted-chip]")).toBeNull();
    expect(chip("Due only").getAttribute("aria-describedby")).toBeNull();
  });

  it("says that a key moves nothing", async () => {
    const shell = seed({ readOnly: true });
    await ready();
    chip("Due only").focus();
    await userEvent.keyboard(alt("ArrowRight"));
    await vi.waitFor(() =>
      expect(announcer()).toBe("Due only stays where it is: the workspace is read-only."),
    );
    expect(updates(shell)).toEqual([]);
  });
});

describe("the keyboard", () => {
  it("moves a focused chip a day earlier or later with Alt and the left and right arrows, through the same command", async () => {
    const shell = seed();
    await ready();
    chip("Due only").focus();
    await userEvent.keyboard(alt("ArrowRight"));
    await vi.waitFor(() => expect(chipDay("Due only")).toBe("2026-12-11"));
    expect(updates(shell)).toEqual([update("i1", keep, set("2026-12-11"))]);
    await vi.waitFor(() => expect(announcer()).toBe(`Due only moved to ${dayText("2026-12-11")}.`));
    await expect.element(page.getByText("Rescheduled KEEL-1", { exact: true })).toBeInTheDocument();
    // The focus is on the chip where it is drawn now.
    await vi.waitFor(() => expect(document.activeElement).toBe(chip("Due only")));

    await userEvent.keyboard(alt("ArrowLeft"));
    await userEvent.keyboard(alt("ArrowLeft"));
    await vi.waitFor(() => expect(chipDay("Due only")).toBe("2026-12-09"));
    expect(updates(shell).map((command) => (command as { due_date: unknown }).due_date)).toEqual([
      set("2026-12-11"),
      set("2026-12-10"),
      set("2026-12-09"),
    ]);
  });

  it("moves a chip a week with Alt and the up and down arrows, both dates of a span", async () => {
    const shell = seed();
    await ready();
    chip("Span").focus();
    await userEvent.keyboard(alt("ArrowDown"));
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    expect(updates(shell)).toEqual([update("i2", set("2026-12-15"), set("2026-12-18"))]);
    await vi.waitFor(() => expect(chipDay("Span")).toBe("2026-12-15"));
    await vi.waitFor(() => expect(document.activeElement).toBe(chip("Span")));
    await userEvent.keyboard(alt("ArrowUp"));
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(2));
    expect(updates(shell)[1]).toEqual(update("i2", set("2026-12-08"), set("2026-12-11")));
  });

  it("moves the due date alone with Alt and Shift and the left and right arrows", async () => {
    const shell = seed();
    await ready();
    chip("Span").focus();
    await userEvent.keyboard(altShift("ArrowRight"));
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    expect(updates(shell)).toEqual([update("i2", keep, set("2026-12-12"))]);
    await vi.waitFor(() => expect(document.activeElement).toBe(chip("Span")));
    await userEvent.keyboard(altShift("ArrowLeft"));
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(2));
    expect(updates(shell)[1]).toEqual(update("i2", keep, set("2026-12-11")));
  });

  it("says why a key moves nothing: the due date would go before the start, or there is none", async () => {
    const shell = seed();
    await ready();
    const today = shell.state.items.find((item) => item.id === "i2");
    if (today) Object.assign(today, { due_date: "2026-12-08" });
    await shell.emitChange([{ type: "item", id: "i2" }]);
    await vi.waitFor(() =>
      expect(chip("Span").getBoundingClientRect().width).toBeLessThan(
        cell("2026-12-08").getBoundingClientRect().width * 1.5,
      ),
    );
    chip("Span").focus();
    await userEvent.keyboard(altShift("ArrowLeft"));
    await vi.waitFor(() =>
      expect(announcer()).toBe("Span stays where it is: it cannot end before it starts."),
    );

    chip("Start only").focus();
    await userEvent.keyboard(altShift("ArrowRight"));
    await vi.waitFor(() => expect(announcer()).toBe("Start only stays where it is: it has no due date."));
    await quiet();
    expect(updates(shell)).toEqual([]);
  });

  it("announces the core's message when it refuses a key's change, and puts the chip back", async () => {
    const shell = seed();
    await ready();
    shell.state.failNext.set(
      "core_execute:update_item",
      refuse({ kind: "validation", message: "invalid: item i1 is deleted" }),
    );
    chip("Due only").focus();
    await userEvent.keyboard(alt("ArrowRight"));
    await vi.waitFor(() =>
      expect(announcer()).toBe("Due only was not moved. invalid: item i1 is deleted"),
    );
    expect(chipDay("Due only")).toBe("2026-12-10");
    await vi.waitFor(() => expect(document.activeElement).toBe(chip("Due only")));
  });

  it("is undone with Ctrl+Z, and from the toast", async () => {
    const shell = seed();
    await ready();
    chip("Due only").focus();
    await userEvent.keyboard(alt("ArrowRight"));
    await vi.waitFor(() => expect(chipDay("Due only")).toBe("2026-12-11"));
    await expect.element(page.getByRole("button", { name: "Undo", exact: true })).toBeInTheDocument();
    await userEvent.keyboard("{Control>}z{/Control}");
    await vi.waitFor(() => expect(chipDay("Due only")).toBe("2026-12-10"));
    expect(updates(shell)).toHaveLength(2);
  });

  it("leaves Alt and the arrows alone on a day, and the day keys alone on a chip", async () => {
    const shell = seed();
    await ready();
    cell("2026-12-16").focus();
    await userEvent.keyboard(alt("ArrowRight"));
    await quiet();
    expect(updates(shell)).toEqual([]);
    expect(document.activeElement).toBe(cell("2026-12-16"));
  });

  it("lists the six shortcuts under ? with the calendar's other keys", async () => {
    seed();
    await ready();
    cell("2026-12-16").focus();
    await userEvent.keyboard("?");
    const dialog = page.getByRole("dialog");
    await expect.element(dialog).toBeInTheDocument();
    const list = (document.querySelector("[role=dialog] section[aria-label=Calendar]") as HTMLElement).innerText;
    for (const [title, keys] of [
      ["Move the item a day earlier", "Alt←"],
      ["Move the item a day later", "Alt→"],
      ["Move the item a week earlier", "Alt↑"],
      ["Move the item a week later", "Alt↓"],
      ["Move the item's due date a day earlier", "AltShift←"],
      ["Move the item's due date a day later", "AltShift→"],
    ] as const) {
      const row = [...document.querySelectorAll<HTMLElement>("[role=dialog] section[aria-label=Calendar] li")].find(
        (entry) => entry.innerText.includes(title),
      );
      expect(row, title).toBeDefined();
      expect(row?.innerText.replace(/\s+/g, ""), title).toContain(keys);
    }
    expect(list).toContain("Open the day's items");
  });
});

describe("keys pressed without waiting for the answer to the one before", () => {
  /** Writes down every text the live region of the calendar holds, in order. */
  function listen() {
    const texts: string[] = [];
    const read = () => {
      const text = announcer();
      if (text && texts[texts.length - 1] !== text) texts.push(text);
    };
    const observer = new MutationObserver(read);
    observer.observe(document.body, { subtree: true, childList: true, characterData: true });
    return { texts, stop: () => observer.disconnect() };
  }

  /** Makes every read of the items fail, as the core's own answer, while it is on. */
  function failItemReads() {
    const internals = (
      window as unknown as {
        __TAURI_INTERNALS__: { invoke: (command: string, args: unknown, options: unknown) => Promise<unknown> };
      }
    ).__TAURI_INTERNALS__;
    const invoke = internals.invoke;
    let failing = false;
    internals.invoke = async (command, args, options) => {
      const query = command === "core_query" ? (args as { query: { type: string } }).query : null;
      if (failing && query?.type === "items") {
        throw { kind: "storage", message: "storage: the index is busy" };
      }
      return invoke(command, args, options);
    };
    return {
      on: () => {
        failing = true;
      },
      off: () => {
        failing = false;
      },
    };
  }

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
    ["Alt and the left arrow", "Due only", alt("ArrowLeft"), "i1", [[keep, set("2026-12-09")], [keep, set("2026-12-08")]]],
    ["Alt and the right arrow", "Due only", alt("ArrowRight"), "i1", [[keep, set("2026-12-11")], [keep, set("2026-12-12")]]],
    [
      "Alt and the up arrow",
      "Span",
      alt("ArrowUp"),
      "i2",
      [[set("2026-12-01"), set("2026-12-04")], [set("2026-11-24"), set("2026-11-27")]],
    ],
    [
      "Alt and the down arrow",
      "Span",
      alt("ArrowDown"),
      "i2",
      [[set("2026-12-15"), set("2026-12-18")], [set("2026-12-22"), set("2026-12-25")]],
    ],
    ["Alt, Shift and the left arrow", "Span", altShift("ArrowLeft"), "i2", [[keep, set("2026-12-10")], [keep, set("2026-12-09")]]],
    ["Alt, Shift and the right arrow", "Span", altShift("ArrowRight"), "i2", [[keep, set("2026-12-12")], [keep, set("2026-12-13")]]],
  ])("sends both changes, in order, for %s pressed twice while the first is on its way", async (_name, title, keys, id, expected) => {
    const shell = seed();
    await ready();
    const release = hold(shell, "core_execute:update_item");
    chip(title).focus();
    await userEvent.keyboard(keys + keys);
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    await quiet();
    // The second key waits: nothing else is sent until the first is answered.
    expect(updates(shell)).toHaveLength(1);
    release();
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(2));
    expect(updates(shell)).toEqual(expected.map(([start, due]) => update(id, start, due)));
  });

  it("plans the second key from the core's answer to the first, not from the day the chip was shown on", async () => {
    const shell = seed();
    await ready();
    // The core makes the due date the 13th whatever it was asked for.
    afterUpdate((id, count) => {
      const item = shell.state.items.find((candidate) => candidate.id === id);
      if (item && count === 1) item.due_date = "2026-12-13";
    });
    const release = hold(shell, "core_execute:update_item");
    chip("Due only").focus();
    await userEvent.keyboard(alt("ArrowRight") + alt("ArrowRight"));
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    release();
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(2));
    expect(updates(shell)[1]).toEqual(update("i1", keep, set("2026-12-14")));
    await vi.waitFor(() => expect(chipDay("Due only")).toBe("2026-12-14"));
    await vi.waitFor(() => expect(announcer()).toBe(`Due only moved to ${dayText("2026-12-14")}.`));
  });

  it("announces each key's move in turn", async () => {
    const shell = seed();
    await ready();
    const heard = listen();
    const release = hold(shell, "core_execute:update_item");
    chip("Due only").focus();
    await userEvent.keyboard(alt("ArrowRight") + alt("ArrowRight"));
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    release();
    await vi.waitFor(() => expect(announcer()).toBe(`Due only moved to ${dayText("2026-12-12")}.`));
    heard.stop();
    expect(heard.texts).toEqual([
      `Due only moved to ${dayText("2026-12-11")}.`,
      `Due only moved to ${dayText("2026-12-12")}.`,
    ]);
  });

  it("says that a key moves nothing when the key before it brought the due date to the start", async () => {
    const shell = seed();
    await ready();
    const heard = listen();
    const release = hold(shell, "core_execute:update_item");
    chip("Span").focus();
    // The span runs from the 8th to the 11th: three keys end it on the 8th, the fourth cannot.
    await userEvent.keyboard(altShift("ArrowLeft").repeat(4));
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    release();
    await vi.waitFor(() =>
      expect(announcer()).toBe("Span stays where it is: it cannot end before it starts."),
    );
    expect(updates(shell)).toHaveLength(3);
    expect(shell.state.items.find((item) => item.id === "i2")?.due_date).toBe("2026-12-08");
    heard.stop();
  });

  it("does not send the keys behind one the core refuses, and says so with the core's message", async () => {
    const shell = seed();
    await ready();
    const heard = listen();
    const release = hold(shell, "core_execute:update_item");
    shell.state.failNext.set(
      "core_execute:update_item",
      refuse({ kind: "validation", message: "invalid: item i1 is deleted" }),
    );
    chip("Due only").focus();
    await userEvent.keyboard(alt("ArrowRight") + alt("ArrowRight"));
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    release();
    await vi.waitFor(() =>
      expect(announcer()).toBe(
        "Due only was not moved. invalid: item i1 is deleted. The key pressed after it was not sent.",
      ),
    );
    await quiet();
    heard.stop();
    expect(updates(shell)).toHaveLength(1);
    expect(chipDay("Due only")).toBe("2026-12-10");
  });

  it("says that an item is no longer there when the core removed it after the key before", async () => {
    const shell = seed();
    await ready();
    const heard = listen();
    afterUpdate((id) => {
      const item = shell.state.items.find((candidate) => candidate.id === id);
      if (item) item.tombstone = { deleted_at: 1, deleted_by: "u1" };
    });
    const release = hold(shell, "core_execute:update_item");
    chip("Due only").focus();
    await userEvent.keyboard(alt("ArrowRight") + alt("ArrowRight"));
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    release();
    await vi.waitFor(() =>
      expect(heard.texts).toContain("Due only was not moved: it is no longer on the calendar."),
    );
    heard.stop();
    expect(updates(shell)).toHaveLength(1);
  });

  it("stops the keys behind a move whose items could not be read, keeps it drawn and undoable, and plans the next key from the items a retry reads", async () => {
    const shell = seed();
    await ready();
    const heard = listen();
    const reads = failItemReads();
    const release = hold(shell, "core_execute:update_item");
    chip("Due only").focus();
    await userEvent.keyboard(alt("ArrowRight") + alt("ArrowRight"));
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    reads.on();
    release();
    await vi.waitFor(() =>
      expect(announcer()).toBe(
        `Due only moved to ${dayText("2026-12-11")}, but the calendar could not be refreshed. storage: the index is busy. The key pressed after it was not sent.`,
      ),
    );
    await quiet();
    heard.stop();
    // The move is made once and still drawn; the key behind it was not planned from the old day.
    expect(updates(shell)).toEqual([update("i1", keep, set("2026-12-11"))]);
    expect(chipDay("Due only")).toBe("2026-12-11");
    await expect.element(page.getByRole("button", { name: "Undo", exact: true })).toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Retry", exact: true })).toBeInTheDocument();

    reads.off();
    await page.getByRole("button", { name: "Retry", exact: true }).click();
    await vi.waitFor(() => expect(page.getByRole("button", { name: "Retry", exact: true }).elements()).toHaveLength(0));
    await vi.waitFor(() => expect(chipDay("Due only")).toBe("2026-12-11"));
    chip("Due only").focus();
    await userEvent.keyboard(alt("ArrowRight"));
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(2));
    expect(updates(shell)[1]).toEqual(update("i1", keep, set("2026-12-12")));
  });

  it("draws what the core holds after an Undo of a move whose items could not be read", async () => {
    const shell = seed();
    await ready();
    const reads = failItemReads();
    const release = hold(shell, "core_execute:update_item");
    chip("Due only").focus();
    await userEvent.keyboard(alt("ArrowRight"));
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    reads.on();
    release();
    await expect.element(page.getByRole("button", { name: "Retry", exact: true })).toBeInTheDocument();
    await vi.waitFor(() => expect(chipDay("Due only")).toBe("2026-12-11"));

    // The error toast covers the toast's Undo button, so the shortcut takes the change back.
    reads.off();
    await userEvent.keyboard("{Control>}z{/Control}");
    await vi.waitFor(() => expect(chipDay("Due only")).toBe("2026-12-10"));
  });

  it("reads the items before it plans a key pressed after a move whose items could not be read, and says why when it cannot", async () => {
    const shell = seed();
    await ready();
    const reads = failItemReads();
    const release = hold(shell, "core_execute:update_item");
    chip("Due only").focus();
    await userEvent.keyboard(alt("ArrowRight"));
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    reads.on();
    release();
    await expect.element(page.getByRole("button", { name: "Retry", exact: true })).toBeInTheDocument();
    await vi.waitFor(() => expect(chipDay("Due only")).toBe("2026-12-11"));

    chip("Due only").focus();
    await userEvent.keyboard(alt("ArrowRight"));
    await vi.waitFor(() =>
      expect(announcer()).toBe(
        "Due only was not moved: the calendar could not be refreshed after the change before. storage: the index is busy",
      ),
    );
    await quiet();
    expect(updates(shell)).toHaveLength(1);

    // With the items readable again the same key reads them first and moves the item once more.
    reads.off();
    chip("Due only").focus();
    await userEvent.keyboard(alt("ArrowRight"));
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(2));
    expect(updates(shell)[1]).toEqual(update("i1", keep, set("2026-12-12")));
    await vi.waitFor(() => expect(announcer()).toBe(`Due only moved to ${dayText("2026-12-12")}.`));
  });

  it("sends nothing for a chip that was picked up before a key's change could not be read back", async () => {
    const shell = seed();
    await ready();
    const reads = failItemReads();
    const from = chip("Span");
    await drag(from, centre(from), [inDay("2026-12-15")], false);
    reads.on();
    chip("Due only").focus();
    await userEvent.keyboard(alt("ArrowRight"));
    await expect.element(page.getByRole("button", { name: "Retry", exact: true })).toBeInTheDocument();
    expect(document.querySelector("[data-slot=calendar-lifted-chip]")).not.toBeNull();
    fire(document, "pointerup", inDay("2026-12-15"));
    await quiet();
    expect(updates(shell)).toEqual([update("i1", keep, set("2026-12-11"))]);
  });

  const WEEK = "/projects/p1/calendar?layout=week&date=2026-12-09";

  /**
   * Presses Alt and `key` `times` times in one task: the keys are all queued before the first one
   * has moved the chip out of the week, where the focus would be lost.
   */
  function pressTogether(target: HTMLElement, key: string, times: number) {
    for (let press = 0; press < times; press += 1) {
      target.dispatchEvent(new KeyboardEvent("keydown", { key, altKey: true, bubbles: true, cancelable: true }));
    }
  }

  it("moves an item again with a queued key after the key before took it out of the displayed week", async () => {
    const shell = seed();
    await ready(WEEK);
    const heard = listen();
    const release = hold(shell, "core_execute:update_item");
    chip("Due only").focus();
    pressTogether(chip("Due only"), "ArrowDown", 2);
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    release();
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(2));
    expect(updates(shell)).toEqual([
      update("i1", keep, set("2026-12-17")),
      update("i1", keep, set("2026-12-24")),
    ]);
    expect(shell.state.items.find((item) => item.id === "i1")?.due_date).toBe("2026-12-24");
    await vi.waitFor(() => expect(announcer()).toBe(`Due only moved to ${dayText("2026-12-24")}.`));
    heard.stop();
    expect(heard.texts).toEqual([
      `Due only moved to ${dayText("2026-12-17")}.`,
      `Due only moved to ${dayText("2026-12-24")}.`,
    ]);
  });

  it("stops and says so when the item of a queued key was deleted after the key before took it out of the week", async () => {
    const shell = seed();
    await ready(WEEK);
    const heard = listen();
    afterUpdate((id) => {
      const item = shell.state.items.find((candidate) => candidate.id === id);
      if (item) item.tombstone = { deleted_at: 1, deleted_by: "u1" };
    });
    const release = hold(shell, "core_execute:update_item");
    chip("Due only").focus();
    pressTogether(chip("Due only"), "ArrowDown", 2);
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    release();
    await vi.waitFor(() =>
      expect(heard.texts).toContain("Due only was not moved: it is no longer on the calendar."),
    );
    await quiet();
    heard.stop();
    expect(updates(shell)).toHaveLength(1);
  });

  it("stops and says why when the item of a queued key cannot be read, and does not call it deleted", async () => {
    const shell = seed();
    await ready(WEEK);
    const heard = listen();
    const release = hold(shell, "core_execute:update_item");
    shell.state.failNext.set(
      "core_query:get_item",
      refuse({ kind: "storage", message: "storage: the index is busy" }),
    );
    chip("Due only").focus();
    pressTogether(chip("Due only"), "ArrowDown", 3);
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    release();
    await vi.waitFor(() =>
      expect(announcer()).toBe(
        "Due only was not moved: it could not be read. storage: the index is busy. The key pressed after it was not sent.",
      ),
    );
    await quiet();
    heard.stop();
    expect(heard.texts.join(" ")).not.toContain("no longer on the calendar");
    expect(updates(shell)).toHaveLength(1);
  });

  it("sends a key pressed while a dropped chip's change is on its way after the answer to it", async () => {
    const shell = seed();
    await ready();
    const release = hold(shell, "core_execute:update_item");
    await moveChip("Due only", "2026-12-15");
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    chip("Due only").focus();
    await userEvent.keyboard(alt("ArrowRight"));
    await quiet();
    expect(updates(shell)).toHaveLength(1);
    release();
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(2));
    expect(updates(shell)).toEqual([
      update("i1", keep, set("2026-12-15")),
      update("i1", keep, set("2026-12-16")),
    ]);
    await vi.waitFor(() => expect(announcer()).toBe(`Due only moved to ${dayText("2026-12-16")}.`));
  });

  it("does not send the keys that wait when the calendar goes away", async () => {
    const shell = seed();
    await ready();
    const release = hold(shell, "core_execute:update_item");
    chip("Due only").focus();
    await userEvent.keyboard(alt("ArrowRight") + alt("ArrowRight"));
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    await cleanup();
    release();
    await quiet();
    expect(updates(shell)).toHaveLength(1);
  });
});

describe("the mark of a violated dependency", () => {
  /** The warning mark of the (first) chip of an item, if it has one. */
  const markOf = (title: string) =>
    chip(title)?.querySelector<HTMLElement>("[data-slot=calendar-chip-violation]") ?? null;

  /** Adds `Later` (KEEL-5, starts on the 14th, after `Due only` is due) as the successor of `Due only`: a kept dependency. */
  function seedLater() {
    const shell = seed();
    task(shell, "i5", "Later", { start: "2026-12-14" });
    shell.state.dependencies.push(dependency("dep1", "i1", "i5"));
    return shell;
  }

  /** Refuses the reads of the dependencies while on. */
  function failDependencyReads() {
    const internals = (
      window as unknown as {
        __TAURI_INTERNALS__: { invoke: (command: string, args: unknown, options: unknown) => Promise<unknown> };
      }
    ).__TAURI_INTERNALS__;
    const invoke = internals.invoke;
    let failing = false;
    internals.invoke = async (command, args, options) => {
      const query = command === "core_query" ? (args as { query: { type: string } }).query : null;
      if (failing && query?.type === "list_dependencies") {
        throw { kind: "storage", message: "storage: the index is busy" };
      }
      return invoke(command, args, options);
    };
    return {
      on: () => {
        failing = true;
      },
      off: () => {
        failing = false;
      },
    };
  }

  it("appears on a chip dropped on a day that makes the violation, once the core has answered the dependencies", async () => {
    const shell = seedLater();
    await ready();
    expect(markOf("Later")).toBeNull();

    const release = hold(shell, "core_query:list_dependencies");
    await moveChip("Later", "2026-12-09");
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    await vi.waitFor(() => expect(chipDay("Later")).toBe("2026-12-09"));
    // The dependencies have not been answered: the chip is on its new day and carries no mark.
    await quiet();
    expect(markOf("Later")).toBeNull();
    release();
    await vi.waitFor(() => expect(markOf("Later")?.getAttribute("aria-label")).toBe("Starts before KEEL-1 is due"));
    expect(chip("Later").getAttribute("aria-label")).toBe("Later, To do, Starts before KEEL-1 is due");
    expect(chipDay("Later")).toBe("2026-12-09");
  });

  it("goes when a drop ends the violation", async () => {
    const shell = seedLater();
    const violated = shell.state.items.find((item) => item.id === "i5");
    if (violated) violated.start_date = "2026-12-09";
    await ready();
    await vi.waitFor(() => expect(markOf("Later")).not.toBeNull());
    await moveChip("Later", "2026-12-14");
    await vi.waitFor(() => expect(chipDay("Later")).toBe("2026-12-14"));
    await vi.waitFor(() => expect(markOf("Later")).toBeNull());
  });

  it("reads the dependencies with the items after a change, so that a read that fails is said and the change stays drawn until a retry reads them", async () => {
    const shell = seedLater();
    await ready();
    const reads = failDependencyReads();
    reads.on();
    await moveChip("Later", "2026-12-09");
    await vi.waitFor(() => expect(updates(shell)).toHaveLength(1));
    await expect
      .element(page.getByText("Rescheduled KEEL-5, but the calendar could not be refreshed", { exact: true }))
      .toBeInTheDocument();
    expect(chipDay("Later")).toBe("2026-12-09");
    expect(markOf("Later")).toBeNull();
    reads.off();
    await page.getByRole("button", { name: "Retry", exact: true }).click();
    await vi.waitFor(() => expect(markOf("Later")).not.toBeNull());
  });

  it("draws the days an Undo put back once the items are read, and holds pointer drops off until the dependencies are read too", async () => {
    const shell = seed();
    await ready();
    const reads = failDependencyReads();
    reads.on();
    await moveChip("Due only", "2026-12-09");
    await expect
      .element(page.getByText("Rescheduled KEEL-1, but the calendar could not be refreshed", { exact: true }))
      .toBeInTheDocument();
    expect(chipDay("Due only")).toBe("2026-12-09");

    // The error toast covers the toast's Undo button, so the shortcut takes the change back.
    await userEvent.keyboard("{Control>}z{/Control}");
    await vi.waitFor(() => expect(chipDay("Due only")).toBe("2026-12-10"));
    const sent = updates(shell).length;
    await moveChip("Due only", "2026-12-15", false);
    expect(document.querySelector("[data-slot=calendar-lifted-chip]")).toBeNull();
    fire(document, "pointerup", inDay("2026-12-15"));
    await quiet();
    expect(updates(shell)).toHaveLength(sent);
    expect(chipDay("Due only")).toBe("2026-12-10");

    // The calendar's own retry reads the dependencies, with no change kept drawn any more.
    reads.off();
    await page.getByRole("button", { name: "Try again" }).click();
    await vi.waitFor(() => expect(page.getByRole("button", { name: "Try again" }).elements()).toHaveLength(0));
    await moveChip("Due only", "2026-12-15");
    await vi.waitFor(() => expect(chipDay("Due only")).toBe("2026-12-15"));
    expect(updates(shell)).toHaveLength(sent + 1);
  });
});
