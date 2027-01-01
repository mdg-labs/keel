import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { fitsLimits } from "@/features/filters/ast";
import { conditionsOf, parseFilterParam } from "@/features/filters/url";
import { readLastOpen } from "@/features/shell/device-state";
import { renderApp } from "@/features/shell/render-app";
import type { Filter_Serialize } from "@/lib/bindings.gen";
import { installMatchMedia } from "@/test/match-media";
import {
  installMockCore,
  node,
  person,
  refuse,
  savedView,
  workflow,
} from "@/test/mock-core";
import { setViewport } from "@/test/viewport";
import { firstDayOfWeek, rangeOf, weekdayOf, weekendDays, weekEnd, weekStart } from "./calendar-days";
import { emulateDatePredicates } from "./test-core";
import { CALENDAR_RESERVE } from "./use-calendar-items";

type Shell = ReturnType<typeof installMockCore>;

const TODO = "s-todo";
const DOING = "s-doing";
const DONE = "s-done";

/** Wednesday 16 December 2026, the day the clock stands on. */
const NOW = new Date(2026, 11, 16, 12, 0, 0);
const FIRST = firstDayOfWeek();

type Dates = { start?: string; due?: string };

/** A shell with the project `p1`, a workflow of three statuses and no items. */
function seed(options: { readOnly?: boolean } = {}): Shell & { asked: { limit?: number; offset?: number }[] } {
  const shell = installMockCore(options);
  const { pages: asked } = emulateDatePredicates();
  const project = node("p1", "project", "KEEL", "Keel");
  project.workflow = "w1";
  shell.state.projects.push(project, node("p2", "project", "WEB", "Website"));
  shell.state.workflows.push(
    workflow("w1", [
      { id: TODO, name: "To do", category: "todo", color: "#6b7280" },
      { id: DOING, name: "In progress", category: "in_progress", color: "#3b82f6" },
      { id: DONE, name: "Done", category: "done", color: "#22c55e" },
    ]),
  );
  shell.state.people.push(person("u1", "Ada Lovelace"));
  return Object.assign(shell, { asked });
}

let numbered = 0;

function task(shell: Shell, title: string, dates: Dates, status = TODO, id?: string) {
  numbered += 1;
  const item = node(id ?? `i${numbered}`, "task", `KEEL-${numbered}`, title);
  item.status = status;
  item.start_date = dates.start ?? null;
  item.due_date = dates.due ?? null;
  item.rank = String(numbered);
  shell.state.items.push(item);
  return item;
}

/** The items of the calendar tests: single dates, a bar across a week, a bar across the month's end, and two that are not on December's grid. */
function seedItems(shell: Shell) {
  task(shell, "Due on the tenth", { due: "2026-12-10" });
  task(shell, "Starts on the third", { start: "2026-12-03" });
  task(shell, "Across a week", { start: "2026-12-09", due: "2026-12-16" }, DOING);
  task(shell, "Across the year end", { start: "2026-12-28", due: "2027-01-05" });
  task(shell, "Late", { due: "2026-12-01" });
  task(shell, "Finished", { due: "2026-12-02" }, DONE);
  task(shell, "Undated", {});
  task(shell, "In the spring", { due: "2026-04-01" });
}

const dialog = () => page.getByRole("dialog");
const grid = () => page.getByRole("grid", { name: "Calendar" });
const cell = (day: string) => document.querySelector<HTMLElement>(`[data-day="${day}"]`) as HTMLElement;
/** The accessible name of a chip is its title, then its status and "overdue", joined by commas. */
const named = (title: string) => new RegExp(`^${title.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}(,|$)`);
const titleOf = (label: string | null) => (label ?? "").split(", ")[0];
const chipsIn = (day: string) => [...cell(day).querySelectorAll<HTMLElement>("[data-slot=calendar-chip]")];
const chipTitles = () =>
  [...document.querySelectorAll<HTMLElement>("[data-slot=calendar-chip]")].map((chip) => titleOf(chip.getAttribute("aria-label")));
/** The computed colour a token resolves to, read off a probe so that colour spaces compare equal. */
function tokenColor(token: string): string {
  const probe = document.createElement("div");
  probe.style.backgroundColor = `var(--${token})`;
  document.body.append(probe);
  const color = getComputedStyle(probe).backgroundColor;
  probe.remove();
  return color;
}

const count = () => document.querySelector("[data-slot=toolbar-start] [data-slot=count]")?.textContent;

/**
 * Refuses the items queries whose page has the `limit` once `fail` is called: the counts of dated
 * items ask for a page of one, the range for pages of 1,000. Call it after `seed`.
 */
function refuseItemsOfPage(limit: number) {
  const internals = (
    window as unknown as {
      __TAURI_INTERNALS__: { invoke: (command: string, args: unknown, options: unknown) => Promise<unknown> };
    }
  ).__TAURI_INTERNALS__;
  const invoke = internals.invoke;
  let failing = false;
  internals.invoke = async (command, args, options) => {
    const query =
      command === "core_query" ? (args as { query: { type: string; page?: { limit?: number } } }).query : null;
    if (failing && query?.type === "items" && query.page?.limit === limit) {
      throw { kind: "storage", message: "storage: the index is busy" };
    }
    return invoke(command, args, options);
  };
  return {
    fail: () => {
      failing = true;
    },
    recover: () => {
      failing = false;
    },
  };
}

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

beforeEach(async () => {
  numbered = 0;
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
});

describe("the month layout", () => {
  it("draws whole weeks around the month, with the weekday names, the range and today marked", async () => {
    const shell = seed();
    seedItems(shell);
    await renderApp("/projects/p1/calendar");
    await expect.element(grid()).toBeInTheDocument();
    await expect.element(page.getByRole("heading", { name: "December 2026" })).toBeInTheDocument();

    const range = rangeOf("month", "2026-12-16", FIRST);
    const days = [...document.querySelectorAll<HTMLElement>("[data-slot=calendar-day]")];
    expect(days.map((day) => day.dataset.day)).toEqual(range.weeks.flat());
    expect(days.length % 7).toBe(0);
    expect(document.querySelectorAll("[role=columnheader]")).toHaveLength(7);
    expect(days.filter((day) => day.dataset.outside).every((day) => !day.dataset.day?.startsWith("2026-12"))).toBe(true);

    const today = cell("2026-12-16");
    expect(today.getAttribute("aria-current")).toBe("date");
    expect(document.querySelectorAll("[aria-current=date]")).toHaveLength(1);
    expect(today.firstElementChild?.className).toContain("text-brand-text");
    expect(getComputedStyle(today.firstElementChild as Element).fontWeight).toBe("600");
  });

  it("tells today, weekends and the days of other months apart by surface tokens", async () => {
    const shell = seed();
    seedItems(shell);
    await renderApp("/projects/p1/calendar");
    await expect.element(grid()).toBeInTheDocument();
    const weekend = weekendDays();
    const days = [...document.querySelectorAll<HTMLElement>("[data-slot=calendar-day]")];
    const background = (day: HTMLElement) => getComputedStyle(day).backgroundColor;
    const number = (day: HTMLElement) => getComputedStyle(day.firstElementChild as Element).color;

    for (const day of days) {
      const date = day.dataset.day as string;
      const outside = day.dataset.outside !== undefined;
      const rests = weekend.has(weekdayOf(date));
      if (date === "2026-12-16") {
        expect(background(day)).toBe(tokenColor("brand-subtle"));
        expect(number(day)).toBe(tokenColor("brand-text"));
      } else {
        expect(background(day), date).toBe(tokenColor(rests ? "surface-sunken" : "background"));
        expect(number(day), date).toBe(tokenColor(outside ? "muted-foreground" : "foreground"));
      }
    }
    expect(days.some((day) => day.dataset.outside !== undefined && weekend.has(weekdayOf(day.dataset.day as string)))).toBe(true);
    expect(days.some((day) => day.dataset.outside === undefined && weekend.has(weekdayOf(day.dataset.day as string)))).toBe(true);
  });

  it("puts an item with one date on that day, and says how many items are shown", async () => {
    const shell = seed();
    seedItems(shell);
    await renderApp("/projects/p1/calendar");
    await expect.element(page.getByRole("button", { name: named("Due on the tenth") })).toBeInTheDocument();

    expect(chipsIn("2026-12-10").map((chip) => titleOf(chip.getAttribute("aria-label")))).toEqual(["Due on the tenth"]);
    expect(chipsIn("2026-12-03").map((chip) => titleOf(chip.getAttribute("aria-label")))).toEqual(["Starts on the third"]);
    expect(chipTitles()).not.toContain("Undated");
    expect(chipTitles()).not.toContain("In the spring");
    // Six items are on the days drawn: the two one-date items, the late and the finished one, and the two bars.
    expect(count()).toBe("6 items");
  });

  it("draws an item with both dates as one bar over its days, again at the start of the next week", async () => {
    const shell = seed();
    seedItems(shell);
    await renderApp("/projects/p1/calendar");
    await expect.element(page.getByRole("button", { name: named("Across a week") }).first()).toBeInTheDocument();

    const nextWeek = weekStart("2026-12-13", FIRST) > "2026-12-13" ? weekStart("2026-12-13", FIRST) : weekStart("2026-12-16", FIRST);
    expect(chipsIn("2026-12-09").map((chip) => titleOf(chip.getAttribute("aria-label")))).toEqual(["Across a week"]);
    expect(chipsIn(nextWeek).map((chip) => titleOf(chip.getAttribute("aria-label")))).toEqual(["Across a week"]);
    expect(chipTitles().filter((title) => title === "Across a week")).toHaveLength(2);

    const unit = cell("2026-12-09").getBoundingClientRect().width;
    const first = chipsIn("2026-12-09")[0] as HTMLElement;
    const days = Math.round((Date.parse(`${weekEnd("2026-12-09", FIRST)}T00:00:00Z`) - Date.parse("2026-12-09T00:00:00Z")) / 86_400_000) + 1;
    expect(first.getBoundingClientRect().width).toBeGreaterThan(unit * (days - 0.2));
    expect(first.getBoundingClientRect().width).toBeLessThan(unit * days);
    const rest = chipsIn(nextWeek)[0] as HTMLElement;
    const restDays = Math.round((Date.parse("2026-12-16T00:00:00Z") - Date.parse(`${nextWeek}T00:00:00Z`)) / 86_400_000) + 1;
    expect(rest.getBoundingClientRect().width).toBeGreaterThan(unit * (restDays - 0.2));
    expect(rest.getBoundingClientRect().width).toBeLessThan(unit * restDays);
    // The bar is square where it goes on and rounded where it ends.
    expect(getComputedStyle(first).borderTopRightRadius).toBe("0px");
    expect(getComputedStyle(first).borderTopLeftRadius).toBe("6px");
    expect(getComputedStyle(rest).borderTopLeftRadius).toBe("0px");
    expect(getComputedStyle(rest).borderTopRightRadius).toBe("6px");
  });

  it("draws a bar that crosses the end of the month on the days of the grid and again in the next month", async () => {
    const shell = seed();
    seedItems(shell);
    await renderApp("/projects/p1/calendar");
    await expect.element(page.getByRole("button", { name: named("Across the year end") })).toBeInTheDocument();
    const rangeEnd = rangeOf("month", "2026-12-16", FIRST).to;
    expect(chipsIn("2026-12-28")).toHaveLength(1);
    const bar = chipsIn("2026-12-28")[0] as HTMLElement;
    expect(getComputedStyle(bar).borderTopRightRadius).toBe("0px");
    expect(rangeEnd >= "2026-12-31").toBe(true);

    await page.getByRole("button", { name: "Next month" }).click();
    await expect.element(page.getByRole("heading", { name: "January 2027" })).toBeInTheDocument();
    await vi.waitFor(() => expect(chipTitles()).toContain("Across the year end"));
    const first = rangeOf("month", "2027-01-16", FIRST).from;
    const startCell = first > "2026-12-28" ? first : "2026-12-28";
    expect(chipsIn(startCell).map((chip) => titleOf(chip.getAttribute("aria-label")))).toEqual(["Across the year end"]);
    const ends = chipsIn("2027-01-05")[0];
    // The bar ends on 5 January, so no chip starts there: it is the same bar as the one that started the week.
    expect(ends).toBeUndefined();
  });

  it("marks a late item with a clock before its key and a finished one never", async () => {
    const shell = seed();
    seedItems(shell);
    await renderApp("/projects/p1/calendar");
    await expect.element(page.getByRole("button", { name: named("Late") })).toBeInTheDocument();
    expect(chipsIn("2026-12-01")[0]?.querySelector("[aria-label=Overdue]")).not.toBeNull();
    expect(chipsIn("2026-12-02")[0]?.querySelector("[aria-label=Overdue]")).toBeNull();
    expect(chipsIn("2026-12-10")[0]?.querySelector("[aria-label=Overdue]")).not.toBeNull();
    expect(chipsIn("2026-12-02")[0]?.getAttribute("data-done")).toBe("true");
  });

  it("shows the key and the status mark of a chip, and the full line in its tooltip", async () => {
    const shell = seed();
    seedItems(shell);
    await renderApp("/projects/p1/calendar");
    const chip = page.getByRole("button", { name: named("Across a week") }).first();
    await expect.element(chip).toBeInTheDocument();
    const element = chipsIn("2026-12-09")[0] as HTMLElement;
    expect(element.querySelector("[data-slot=status-mark]")?.getAttribute("data-category")).toBe("in_progress");
    expect(element.querySelector("[data-slot=item-key]")?.textContent).toBe("KEEL-3");
    expect(element.getBoundingClientRect().height).toBe(22);
    await chip.hover();
    await expect
      .poll(() => document.querySelector("[data-slot=tooltip-popup]")?.textContent)
      .toBe("KEEL-3 Across a week");
  });

  it("shows as many chips as fit in a day and the rest as +N more, which opens the day's items", async () => {
    const shell = seed();
    for (let index = 1; index <= 8; index += 1) task(shell, `Busy ${index}`, { due: "2026-12-10" });
    task(shell, "Elsewhere", { due: "2026-12-11" });
    await renderApp("/projects/p1/calendar");
    const more = page.getByRole("button", { name: /^\+\d+ more$/ });
    await expect.element(more).toBeInTheDocument();

    const shown = chipsIn("2026-12-10").length;
    expect(shown).toBeGreaterThan(0);
    expect(shown).toBeLessThan(8);
    const lastLine = cell("2026-12-10").lastElementChild as HTMLElement;
    expect(lastLine.textContent).toBe(`+${8 - shown} more`);
    expect(chipsIn("2026-12-11")).toHaveLength(1);

    await more.click();
    await expect.element(page.getByRole("dialog")).toBeInTheDocument();
    const rows = document.querySelectorAll("[data-slot=calendar-day-items] button");
    expect(rows).toHaveLength(8);
    expect(rows[0]?.textContent).toContain("Busy 1");
  });

  it("scrolls the rows of a long day inside the popover, and brings a focused row into view", async () => {
    const shell = seed();
    for (let index = 1; index <= 40; index += 1) task(shell, `Busy ${index}`, { due: "2026-12-10" });
    await renderApp("/projects/p1/calendar");
    await page.getByRole("button", { name: /^\+\d+ more$/ }).click();
    await expect.element(page.getByRole("dialog")).toBeInTheDocument();

    const list = document.querySelector("[data-slot=calendar-day-list]") as HTMLElement;
    expect(list.querySelectorAll("button")).toHaveLength(40);
    expect(getComputedStyle(list).overflowY).toBe("auto");
    expect(list.clientHeight).toBeLessThan(list.scrollHeight);
    expect(list.clientHeight).toBeLessThanOrEqual(288);
    const rows = [...list.querySelectorAll<HTMLElement>("button")];
    expect(rows.map((row) => row.offsetHeight)).toEqual(rows.map(() => 32));
    const last = rows[rows.length - 1] as HTMLElement;
    expect(last.getBoundingClientRect().bottom).toBeGreaterThan(list.getBoundingClientRect().bottom);

    last.focus();
    await vi.waitFor(() => expect(list.scrollTop).toBeGreaterThan(0));
    expect(last.getBoundingClientRect().bottom).toBeLessThanOrEqual(list.getBoundingClientRect().bottom + 1);
    expect(last.getBoundingClientRect().top).toBeGreaterThanOrEqual(list.getBoundingClientRect().top - 1);
  });

  it("names a chip for its title, its status and whether it is overdue", async () => {
    const shell = seed();
    seedItems(shell);
    await renderApp("/projects/p1/calendar");
    await expect.element(page.getByRole("button", { name: named("Late") })).toBeInTheDocument();
    const label = (day: string) => chipsIn(day)[0]?.getAttribute("aria-label");
    expect(label("2026-12-01")).toBe("Late, To do, overdue");
    expect(label("2026-12-02")).toBe("Finished, Done");
    expect(label("2026-12-03")).toBe("Starts on the third, To do");
    expect(label("2026-12-09")).toBe("Across a week, In progress");
    expect(page.getByRole("button", { name: "Late, To do, overdue", exact: true }).elements()).toHaveLength(1);
  });

  it("opens the item's panel from a chip and marks the chip selected, and redraws when the item changes elsewhere", async () => {
    const shell = seed();
    const item = task(shell, "Move me", { due: "2026-12-10" }, TODO, "move");
    const { router } = await renderApp("/projects/p1/calendar");
    await page.getByRole("button", { name: named("Move me") }).click();
    await vi.waitFor(() => expect(router.state.location.search).toMatchObject({ item: "move" }));
    await vi.waitFor(() => expect(chipsIn("2026-12-10")[0]?.getAttribute("data-selected")).toBe("true"));

    item.due_date = "2026-12-12";
    await shell.emitChange([{ type: "item", id: "move" }]);
    await vi.waitFor(() => expect(chipsIn("2026-12-12")).toHaveLength(1));
    expect(chipsIn("2026-12-10")).toHaveLength(0);
  });

  it("opens the panel with Enter on a focused chip", async () => {
    const shell = seed();
    task(shell, "Keyed", { due: "2026-12-10" }, TODO, "keyed");
    const { router } = await renderApp("/projects/p1/calendar");
    await expect.element(page.getByRole("button", { name: named("Keyed") })).toBeInTheDocument();
    chipsIn("2026-12-10")[0]?.focus();
    await userEvent.keyboard("{Enter}");
    await vi.waitFor(() => expect(router.state.location.search).toMatchObject({ item: "keyed" }));
  });
});

describe("the week layout", () => {
  it("draws seven day columns for the week of the shown day, with its range, and the items on them", async () => {
    const shell = seed();
    seedItems(shell);
    const { router } = await renderApp("/projects/p1/calendar?layout=week&date=2026-12-16");
    await expect.element(page.getByRole("button", { name: named("Across a week") })).toBeInTheDocument();

    const start = weekStart("2026-12-16", FIRST);
    const days = [...document.querySelectorAll<HTMLElement>("[data-slot=calendar-day]")].map((day) => day.dataset.day);
    expect(days).toEqual(rangeOf("week", "2026-12-16", FIRST).weeks[0]);
    expect(days[0]).toBe(start);
    expect(document.querySelector("[data-slot=calendar-range]")?.textContent).toMatch(/^\d+ to \d+ December$/);
    // The week holds the end of the bar that began on the ninth, and nothing else.
    expect(chipTitles()).toEqual(["Across a week"]);
    expect(count()).toBe("1 item");
    expect(router.state.location.search).toMatchObject({ layout: "week", date: "2026-12-16" });
    expect(document.querySelector("[data-slot=calendar-week]")).not.toBeNull();
  });

  it("shows every chip of a day, however many there are", async () => {
    const shell = seed();
    for (let index = 1; index <= 12; index += 1) task(shell, `Busy ${index}`, { due: "2026-12-16" });
    await renderApp("/projects/p1/calendar?layout=week");
    await expect.element(page.getByRole("button", { name: named("Busy 12") })).toBeInTheDocument();
    expect(chipsIn("2026-12-16")).toHaveLength(12);
    expect(page.getByRole("button", { name: /more$/ }).elements()).toEqual([]);
  });

  it("splits a bar that spans the week boundary over two weeks", async () => {
    const shell = seed();
    seedItems(shell);
    await renderApp("/projects/p1/calendar?layout=week&date=2026-12-10");
    await expect.element(page.getByRole("button", { name: named("Across a week") })).toBeInTheDocument();
    const end = weekEnd("2026-12-10", FIRST);
    const bar = chipsIn("2026-12-09")[0] as HTMLElement;
    expect(bar).toBeDefined();
    expect(getComputedStyle(bar).borderTopRightRadius).toBe("0px");
    expect(end >= "2026-12-12").toBe(true);
  });
});

describe("the width of the grid", () => {
  afterEach(async () => {
    document.documentElement.style.zoom = "";
    await setViewport(1280, 800);
  });

  // A display scaled above 100% can draw a 1px hairline narrower than 1 CSS px; CSS zoom does the same.
  // The device widths of `more` are ones where a bar a fraction of a pixel past its row gives a scrollbar.
  for (const [scale, more] of [
    [1, []],
    [1.25, [1353, 1358]],
    [1.5, []],
    [1.75, [1357]],
  ] as const) {
    it(`never scrolls sideways at ${scale * 100}% display scaling, with bars that span weeks`, async () => {
      const shell = seed();
      task(shell, "Over every week drawn", { start: "2026-11-25", due: "2027-01-20" });
      task(shell, "Across a week", { start: "2026-12-09", due: "2026-12-16" });
      document.documentElement.style.zoom = String(scale);
      await setViewport(1024 * scale, 800 * scale);
      await renderApp("/projects/p1/calendar");
      await expect.element(page.getByRole("button", { name: named("Across a week") }).first()).toBeInTheDocument();
      const hairline = parseFloat(getComputedStyle(cell("2026-12-16")).borderRightWidth);
      if (scale === 1) expect(hairline).toBe(1);
      else expect(hairline).toBeLessThan(1);

      const sidebarEdge = () =>
        (document.querySelector("[data-slot=sidebar-inset]") as HTMLElement).getBoundingClientRect().left;
      const overflows: string[] = [];
      for (const layout of ["Month", "Week"]) {
        await page.getByRole("radio", { name: layout }).click();
        await vi.waitFor(() =>
          expect(document.querySelector(`[data-slot=calendar-${layout.toLowerCase()}]`)).not.toBeNull(),
        );
        for (const sidebar of ["open", "closed"]) {
          await vi.waitFor(() => expect(sidebarEdge()).toBe(sidebar === "open" ? 240 * scale : 0));
          for (const width of [...[1024, 1280, 1600].map((named) => named * scale), ...more]) {
            await setViewport(width, 800 * scale);
            const calendar = grid().element();
            // A bar that goes on in the next week reaches the edge, which is where it could stick out.
            const edge = Math.max(
              ...[...calendar.querySelectorAll("[data-slot=calendar-chip]")].map(
                (chip) => chip.getBoundingClientRect().right,
              ),
            );
            expect(edge).toBeGreaterThan(calendar.getBoundingClientRect().right - scale);
            const beyond = calendar.scrollWidth - calendar.clientWidth;
            if (beyond > 0) overflows.push(`${layout}, sidebar ${sidebar}, ${width / scale}px: ${beyond}px`);
          }
          await userEvent.keyboard("{Control>}b{/Control}");
        }
      }
      expect(overflows).toEqual([]);
    });
  }
});

describe("the navigation row", () => {
  it("switches between month and week, keeps the shown day in the URL, and steps and returns to today", async () => {
    const shell = seed();
    seedItems(shell);
    const { router } = await renderApp("/projects/p1/calendar");
    await expect.element(page.getByRole("heading", { name: "December 2026" })).toBeInTheDocument();

    await page.getByRole("radio", { name: "Week" }).click();
    await vi.waitFor(() => expect(router.state.location.search).toMatchObject({ layout: "week" }));
    expect(document.querySelectorAll("[data-slot=calendar-day]")).toHaveLength(7);

    await page.getByRole("button", { name: "Next week" }).click();
    await vi.waitFor(() => expect(router.state.location.search).toMatchObject({ date: "2026-12-23" }));
    await page.getByRole("button", { name: "Previous week" }).click();
    await page.getByRole("button", { name: "Previous week" }).click();
    await vi.waitFor(() => expect(router.state.location.search).toMatchObject({ date: "2026-12-09" }));

    await page.getByRole("radio", { name: "Month" }).click();
    await vi.waitFor(() => expect(router.state.location.search.layout).toBeUndefined());
    expect(router.state.location.search).toMatchObject({ date: "2026-12-09" });

    await page.getByRole("button", { name: "Previous month" }).click();
    await expect.element(page.getByRole("heading", { name: "November 2026" })).toBeInTheDocument();
    await page.getByRole("button", { name: "Today", exact: true }).click();
    await expect.element(page.getByRole("heading", { name: "December 2026" })).toBeInTheDocument();
    expect(router.state.location.search.date).toBeUndefined();
  });

  it("is the calendar's own row under the toolbar, above the weekday names, and not in the toolbar", async () => {
    const shell = seed();
    seedItems(shell);
    await renderApp("/projects/p1/calendar");
    await expect.element(grid()).toBeInTheDocument();
    const row = document.querySelector<HTMLElement>("[data-slot=calendar-nav]") as HTMLElement;
    const toolbar = document.querySelector<HTMLElement>("[data-slot=toolbar]") as HTMLElement;
    expect(toolbar.contains(row)).toBe(false);
    expect(row.getBoundingClientRect().height).toBe(40);
    expect(row.getBoundingClientRect().top).toBeGreaterThanOrEqual(toolbar.getBoundingClientRect().bottom);
    expect(row.getBoundingClientRect().bottom).toBeLessThanOrEqual(
      (document.querySelector("[role=columnheader]") as HTMLElement).getBoundingClientRect().top,
    );
    expect(getComputedStyle(row).borderBottomWidth).toBe("1px");
    for (const control of ["Calendar layout", "Previous month", "Next month"]) {
      expect(toolbar.querySelector(`[aria-label="${control}"]`)).toBeNull();
    }
    expect(toolbar.textContent).not.toContain("Today");
  });

  it("shows the layout, previous, next, Today and the range, none clipped, at 1024 px with the sidebar open", async () => {
    const shell = seed();
    seedItems(shell);
    await setViewport(1024, 768);
    await renderApp("/projects/p1/calendar");
    await expect.element(page.getByRole("heading", { name: "December 2026" })).toBeInTheDocument();
    expect(
      (document.querySelector("[data-slot=sidebar-inset]") as HTMLElement).getBoundingClientRect().left,
    ).toBeGreaterThanOrEqual(200);

    for (const query of ["", "?layout=week"]) {
      if (query) {
        await page.getByRole("radio", { name: "Week" }).click();
        await expect.element(page.getByRole("heading", { name: /^\d+ to \d+ December$/ })).toBeInTheDocument();
      }
      const row = document.querySelector<HTMLElement>("[data-slot=calendar-nav]") as HTMLElement;
      const bounds = row.getBoundingClientRect();
      expect(row.scrollWidth).toBeLessThanOrEqual(row.clientWidth);
      expect(getComputedStyle(row).overflowX).toBe("visible");
      const unit = query ? "week" : "month";
      const controls = [
        row.querySelector<HTMLElement>('[role=radio][aria-checked=true]'),
        row.querySelector<HTMLElement>(`[aria-label="Previous ${unit}"]`),
        row.querySelector<HTMLElement>(`[aria-label="Next ${unit}"]`),
        [...row.querySelectorAll<HTMLElement>("button")].find((button) => button.textContent === "Today") ?? null,
        row.querySelector<HTMLElement>("[data-slot=calendar-range]"),
      ];
      expect(controls.every((control) => control !== null)).toBe(true);
      expect(row.querySelectorAll("[role=radio]")).toHaveLength(2);
      for (const control of controls as HTMLElement[]) {
        const box = control.getBoundingClientRect();
        expect(box.width).toBeGreaterThan(0);
        expect(box.left).toBeGreaterThanOrEqual(bounds.left);
        expect(box.right).toBeLessThanOrEqual(bounds.right);
        expect(box.top).toBeGreaterThanOrEqual(bounds.top);
        expect(box.bottom).toBeLessThanOrEqual(bounds.bottom);
        expect(box.right).toBeLessThanOrEqual(window.innerWidth);
        // What is drawn there is the control itself: nothing clips or covers it.
        const hit = document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2);
        expect(hit !== null && control.contains(hit)).toBe(true);
      }
      const range = (controls[4] as HTMLElement).getBoundingClientRect();
      expect((controls[4] as HTMLElement).scrollWidth).toBeLessThanOrEqual(Math.ceil(range.width));
    }
  });

  it("keeps the tab order of the toolbar, then the row, then the days", async () => {
    const shell = seed();
    seedItems(shell);
    await renderApp("/projects/p1/calendar");
    await expect.element(grid()).toBeInTheDocument();
    (page.getByRole("button", { name: "New item", exact: true }).element() as HTMLElement).focus();
    const names: (string | null)[] = [];
    for (let step = 0; step < 4; step += 1) {
      await userEvent.tab();
      const active = document.activeElement as HTMLElement;
      names.push(active.getAttribute("aria-label") ?? active.textContent);
    }
    expect(names).toEqual(["Month", "Previous month", "Next month", "Today"]);
    await userEvent.tab();
    expect((document.activeElement as HTMLElement).closest("[role=grid]")).not.toBeNull();
  });

  it("reads the layout and the day from the URL", async () => {
    const shell = seed();
    seedItems(shell);
    await renderApp("/projects/p1/calendar?date=2026-04-20");
    await expect.element(page.getByRole("heading", { name: "April 2026" })).toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: named("In the spring") })).toBeInTheDocument();
    expect(count()).toBe("1 item");
  });

  it("keeps the switch to the list and the board, with the calendar as the third page", async () => {
    const shell = seed();
    seedItems(shell);
    const { router } = await renderApp("/projects/p1/calendar");
    const views = page.getByRole("navigation", { name: "View" });
    await expect.element(views.getByRole("link", { name: "Calendar" })).toHaveAttribute("aria-current", "page");
    await views.getByRole("link", { name: "List" }).click();
    await vi.waitFor(() => expect(router.state.location.pathname).toBe("/projects/p1/list"));
    await views.getByRole("link", { name: "Calendar" }).click();
    await vi.waitFor(() => expect(router.state.location.pathname).toBe("/projects/p1/calendar"));
    expect(readLastOpen()).toEqual({ projectId: "p1", view: "calendar" });
  });
});

describe("the filter", () => {
  const filter = encodeURIComponent(JSON.stringify({ v: 1, all: [{ field: "status", is: [DOING] }] }));

  it("shows only the items that match, asks for them with the project, the range and the conditions", async () => {
    const shell = seed();
    seedItems(shell);
    await renderApp(`/projects/p1/calendar?filter=${filter}`);
    await expect.element(page.getByRole("button", { name: named("Across a week") }).first()).toBeInTheDocument();
    expect(chipTitles().filter((title) => title !== "Across a week")).toEqual([]);
    expect(count()).toBe("1 item");

    const asked = shell
      .callsOf("core_query:items")
      .map((call) => (call.payload as { query: { filter: { value: Filter_Serialize[] } } }).query.filter.value);
    const ranged = asked.find((parts) => parts.some((part) => part.type === "or" && part.value.length === 4));
    expect(ranged).toBeDefined();
    expect(ranged).toContainEqual({ type: "predicate", value: { type: "status", statuses: [DOING] } });
    expect(ranged).toContainEqual({ type: "predicate", value: { type: "project", projects: ["p1"] } });
    const overlap = ranged?.find((part) => part.type === "or");
    const range = rangeOf("month", "2026-12-16", FIRST);
    expect(overlap).toEqual({
      type: "or",
      value: [
        { type: "predicate", value: { type: "start_date", date: { type: "between", from: range.from, to: range.to } } },
        { type: "predicate", value: { type: "due_date", date: { type: "between", from: range.from, to: range.to } } },
        {
          type: "and",
          value: [
            { type: "predicate", value: { type: "start_date", date: { type: "before", date: range.from } } },
            { type: "predicate", value: { type: "due_date", date: { type: "after", date: range.to } } },
          ],
        },
        {
          type: "and",
          value: [
            { type: "predicate", value: { type: "due_date", date: { type: "before", date: range.from } } },
            { type: "predicate", value: { type: "start_date", date: { type: "after", date: range.to } } },
          ],
        },
      ],
    });
  });

  it("reads an item whose start is after its due date, and draws it on every day between them", async () => {
    const shell = seed();
    task(shell, "Backwards", { start: "2027-02-10", due: "2026-10-05" });
    await renderApp("/projects/p1/calendar");
    await expect.element(page.getByRole("button", { name: named("Backwards") }).first()).toBeInTheDocument();
    const range = rangeOf("month", "2026-12-16", FIRST);
    // A bar that goes on past a week is drawn again at the start of the next one.
    for (const week of range.weeks) {
      expect(chipsIn(week[0] as string).map((chip) => titleOf(chip.getAttribute("aria-label")))).toEqual(["Backwards"]);
    }
    expect(count()).toBe("1 item");
  });

  it("says there are too many conditions for the calendar instead of dropping one", async () => {
    const shell = seed();
    seedItems(shell);
    const all = Array.from({ length: 400 }, (_, index) => ({ field: "title", contains: `t${index}` }));
    const read = conditionsOf(parseFilterParam({ v: 1, all }));
    expect(fitsLimits(read, CALENDAR_RESERVE)).toBe(false);
    const param = encodeURIComponent(JSON.stringify({ v: 1, all }));
    const { router } = await renderApp(`/projects/p1/calendar?filter=${param}`);
    await expect.element(page.getByText("The calendar could not be loaded")).toBeInTheDocument();
    await expect.element(page.getByText(/too many conditions for the calendar/)).toBeInTheDocument();
    expect(page.getByRole("button", { name: "Try again" }).elements()).toEqual([]);
    expect(shell.asked.filter((asked) => asked.limit === 1000)).toEqual([]);
    expect(router.state.location.search.filter?.all).toHaveLength(read.length);
    await expect.element(page.getByRole("button", { name: "Today", exact: true })).toBeInTheDocument();
  });

  it("says that nothing matches, not that nothing is dated, and clears the filter", async () => {
    const shell = seed();
    seedItems(shell);
    const none = encodeURIComponent(JSON.stringify({ v: 1, all: [{ field: "status", is: ["gone"] }] }));
    const { router } = await renderApp(`/projects/p1/calendar?filter=${none}`);
    await expect.element(page.getByText("Nothing matches the filter", { exact: true })).toBeInTheDocument();
    expect(page.getByText("No dated items").elements()).toEqual([]);
    await expect.element(page.getByRole("button", { name: "Today", exact: true })).toBeInTheDocument();
    await page.getByRole("button", { name: "Clear filters", exact: true }).first().click();
    await vi.waitFor(() => expect(router.state.location.search.filter).toBeUndefined());
    await expect.element(page.getByRole("button", { name: named("Across a week") }).first()).toBeInTheDocument();
  });
});

describe("loading more than a page", () => {
  it("reads pages until the total is read", async () => {
    const shell = seed();
    for (let index = 1; index <= 1002; index += 1) task(shell, `Many ${index}`, { due: "2026-12-10" });
    await renderApp("/projects/p1/calendar?layout=week&date=2026-12-10");
    await vi.waitFor(() => expect(count()).toBe("1,002 items"));
    const pages = shell.asked.filter((requested) => requested.limit === 1000);
    expect(pages.map((requested) => requested.offset)).toEqual([0, 1000]);
  });
});

describe("the states", () => {
  it("shows a skeleton of day cells after 200 ms while the items are read, never before", async () => {
    const shell = seed();
    seedItems(shell);
    const release = hold(shell, "core_query:items");
    await renderApp("/projects/p1/calendar");
    await expect.element(grid()).toBeInTheDocument();
    expect(page.getByRole("status", { name: "Loading calendar" }).elements()).toEqual([]);
    expect(document.querySelector("[data-slot=skeleton]")).toBeNull();
    await expect.element(page.getByText("Loading calendar")).toBeInTheDocument();
    expect(document.querySelectorAll("[data-slot=calendar-day] [data-slot=skeleton]").length).toBeGreaterThan(0);
    expect(document.querySelectorAll("[data-slot=calendar-day]").length).toBeGreaterThan(27);
    await expect.element(page.getByRole("button", { name: "Today", exact: true })).toBeInTheDocument();

    release();
    await expect.element(page.getByRole("button", { name: named("Due on the tenth") })).toBeInTheDocument();
    expect(document.querySelector("[data-slot=calendar-day] [data-slot=skeleton]")).toBeNull();
  });

  it("says how to give an item a date when the project has none with a date, and keeps the toolbar and the navigation row", async () => {
    const shell = seed();
    task(shell, "Undated", {});
    const { router } = await renderApp("/projects/p1/calendar");
    await expect.element(page.getByText("No dated items", { exact: true })).toBeInTheDocument();
    await expect
      .element(page.getByText("Give an item a start or a due date to see it here."))
      .toBeInTheDocument();
    expect(page.getByRole("grid").elements()).toEqual([]);
    await expect.element(page.getByRole("button", { name: "Next month" })).toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Today", exact: true })).toBeInTheDocument();
    await expect.element(page.getByRole("heading", { name: "December 2026" })).toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/projects/p1/calendar");
  });

  it("still shows the grid for a month without items when the project has dated ones elsewhere", async () => {
    const shell = seed();
    seedItems(shell);
    await renderApp("/projects/p1/calendar?date=2026-09-10");
    await expect.element(page.getByRole("heading", { name: "September 2026" })).toBeInTheDocument();
    await expect.element(grid()).toBeInTheDocument();
    await vi.waitFor(() => expect(count()).toBe("0 items"));
    expect(page.getByText("No dated items").elements()).toEqual([]);
  });

  it("keeps the items it has and says so when a refresh fails", async () => {
    const shell = seed();
    const item = task(shell, "Stays", { due: "2026-12-10" });
    await renderApp("/projects/p1/calendar");
    await expect.element(page.getByRole("button", { name: named("Stays") })).toBeInTheDocument();

    item.due_date = "2026-12-11";
    shell.state.failNext.set(
      "core_query:items",
      refuse({ kind: "storage", message: "storage: the index is busy" }),
    );
    await shell.emitChange([{ type: "item", id: item.id }]);
    await expect.element(page.getByText("The calendar could not be refreshed", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText("storage: the index is busy")).toBeInTheDocument();
    expect(page.getByRole("button", { name: named("Stays") }).elements()).toHaveLength(1);

    await page.getByRole("button", { name: "Try again", exact: true }).click();
    await expect.element(page.getByText("The calendar could not be refreshed")).not.toBeInTheDocument();
    await vi.waitFor(() => expect(chipsIn("2026-12-11")).toHaveLength(1));
  });

  it("does not say there are no dated items from a count it could not refresh, and shows the rows it read", async () => {
    const shell = seed();
    const item = task(shell, "Dated since", {});
    const counts = refuseItemsOfPage(1);
    await renderApp("/projects/p1/calendar");
    await expect.element(page.getByText("No dated items", { exact: true })).toBeInTheDocument();

    item.due_date = "2026-12-11";
    counts.fail();
    await shell.emitChange([{ type: "item", id: item.id }]);
    await expect.element(page.getByText("The calendar could not be refreshed", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: named("Dated since") })).toBeInTheDocument();
    expect(page.getByText("No dated items").elements()).toEqual([]);

    counts.recover();
    await page.getByRole("button", { name: "Try again", exact: true }).click();
    await expect.element(page.getByText("The calendar could not be refreshed")).not.toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: named("Dated since") })).toBeInTheDocument();
  });

  it("keeps the refresh error beside the empty state when the count that says it is empty was refreshed", async () => {
    const shell = seed();
    const item = task(shell, "Undated", {});
    const range = refuseItemsOfPage(1000);
    await renderApp("/projects/p1/calendar");
    await expect.element(page.getByText("No dated items", { exact: true })).toBeInTheDocument();

    range.fail();
    await shell.emitChange([{ type: "item", id: item.id }]);
    await expect.element(page.getByText("The calendar could not be refreshed", { exact: true })).toBeInTheDocument();
    expect(page.getByText("No dated items").elements()).toHaveLength(1);

    range.recover();
    await page.getByRole("button", { name: "Try again", exact: true }).click();
    await expect.element(page.getByText("The calendar could not be refreshed")).not.toBeInTheDocument();
    expect(page.getByText("No dated items").elements()).toHaveLength(1);
  });

  it("shows the error with the core's message and a retry, and never an empty calendar", async () => {
    const shell = seed();
    seedItems(shell);
    shell.state.failNext.set(
      "core_query:items",
      refuse({ kind: "storage", message: "storage: the index is not readable" }),
    );
    await renderApp("/projects/p1/calendar");
    await expect.element(page.getByText("The calendar could not be loaded", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText("storage: the index is not readable")).toBeInTheDocument();
    expect(page.getByText("No dated items").elements()).toEqual([]);
    expect(page.getByRole("grid").elements()).toEqual([]);
    await expect.element(page.getByRole("button", { name: "Next month" })).toBeInTheDocument();

    await page.getByRole("button", { name: "Try again", exact: true }).click();
    await expect.element(page.getByRole("button", { name: named("Due on the tenth") })).toBeInTheDocument();
    expect(page.getByText("The calendar could not be loaded").elements()).toEqual([]);
  });
});

describe("the keyboard", () => {
  async function ready(path = "/projects/p1/calendar") {
    const rendered = await renderApp(path);
    await expect.element(page.getByRole("button", { name: named("Due on the tenth") })).toBeInTheDocument();
    return rendered;
  }

  it("is one tab stop for the days, on today until a day is focused", async () => {
    const shell = seed();
    seedItems(shell);
    await ready();
    const stops = [...document.querySelectorAll<HTMLElement>("[data-slot=calendar-day]")].filter(
      (day) => day.tabIndex === 0,
    );
    expect(stops.map((day) => day.dataset.day)).toEqual(["2026-12-16"]);
  });

  it("moves between days with the arrows and h, j, k and l, by a week with up and down", async () => {
    const shell = seed();
    seedItems(shell);
    await ready();
    cell("2026-12-16").focus();
    await userEvent.keyboard("{ArrowRight}");
    expect(document.activeElement).toBe(cell("2026-12-17"));
    await userEvent.keyboard("{ArrowLeft}{ArrowLeft}");
    expect(document.activeElement).toBe(cell("2026-12-15"));
    await userEvent.keyboard("{ArrowDown}");
    expect(document.activeElement).toBe(cell("2026-12-22"));
    await userEvent.keyboard("{ArrowUp}{ArrowUp}");
    expect(document.activeElement).toBe(cell("2026-12-08"));
    await userEvent.keyboard("l");
    expect(document.activeElement).toBe(cell("2026-12-09"));
    await userEvent.keyboard("h");
    expect(document.activeElement).toBe(cell("2026-12-08"));
    await userEvent.keyboard("j");
    expect(document.activeElement).toBe(cell("2026-12-15"));
    await userEvent.keyboard("k");
    expect(document.activeElement).toBe(cell("2026-12-08"));
    expect(cell("2026-12-08").tabIndex).toBe(0);
    expect(cell("2026-12-16").tabIndex).toBe(-1);
  });

  it("goes to the first and last day of the week with Home and End", async () => {
    const shell = seed();
    seedItems(shell);
    await ready();
    cell("2026-12-16").focus();
    await userEvent.keyboard("{End}");
    expect(document.activeElement).toBe(cell(weekEnd("2026-12-16", FIRST)));
    await userEvent.keyboard("{Home}");
    expect(document.activeElement).toBe(cell(weekStart("2026-12-16", FIRST)));
  });

  it("shows the next or previous range when a move leaves the days drawn, with the focus on the day moved to", async () => {
    const shell = seed();
    seedItems(shell);
    const { router } = await ready();
    const last = rangeOf("month", "2026-12-16", FIRST).to;
    cell(last).focus();
    await userEvent.keyboard("{ArrowRight}");
    await vi.waitFor(() => expect(document.activeElement).toBe(cell(addOne(last))));
    expect(router.state.location.search).toMatchObject({ date: addOne(last) });
    await expect.element(page.getByRole("heading", { name: "January 2027" })).toBeInTheDocument();
  });

  it("goes to the previous and next month with PageUp and PageDown, and by a week in the week layout", async () => {
    const shell = seed();
    seedItems(shell);
    const { router } = await ready();
    cell("2026-12-16").focus();
    await userEvent.keyboard("{PageDown}");
    await vi.waitFor(() => expect(document.activeElement).toBe(cell("2027-01-16")));
    await expect.element(page.getByRole("heading", { name: "January 2027" })).toBeInTheDocument();
    await userEvent.keyboard("{PageUp}{PageUp}");
    await vi.waitFor(() => expect(document.activeElement).toBe(cell("2026-11-16")));
    await expect.element(page.getByRole("heading", { name: "November 2026" })).toBeInTheDocument();

    await router.navigate({
      to: "/projects/$projectId/calendar",
      params: { projectId: "p1" },
      search: { layout: "week", date: "2026-12-16" },
    });
    await vi.waitFor(() => expect(document.querySelectorAll("[data-slot=calendar-day]")).toHaveLength(7));
    cell("2026-12-16").focus();
    await userEvent.keyboard("{PageDown}");
    await vi.waitFor(() => expect(document.activeElement).toBe(cell("2026-12-23")));
  });

  it("opens the items of a day with Enter, and Esc closes them with the focus back on the day", async () => {
    const shell = seed();
    seedItems(shell);
    const { router } = await ready();
    cell("2026-12-10").focus();
    await userEvent.keyboard("{Enter}");
    await expect.element(dialog()).toBeInTheDocument();
    // The bar that began on the ninth is on the tenth too, ahead of the item due on it.
    const rows = [...document.querySelectorAll("[data-slot=calendar-day-items] button")];
    expect(rows.map((row) => row.textContent)).toEqual([
      expect.stringContaining("Across a week"),
      expect.stringContaining("Due on the tenth"),
    ]);
    await userEvent.keyboard("{Escape}");
    await expect.element(dialog()).not.toBeInTheDocument();
    await vi.waitFor(() => expect(document.activeElement).toBe(cell("2026-12-10")));

    cell("2026-12-10").focus();
    await userEvent.keyboard("{Enter}");
    await page.getByRole("button", { name: /Due on the tenth/ }).first().click();
    await vi.waitFor(() => expect(router.state.location.search.item).toBe("i1"));
    await vi.waitFor(() => expect(document.querySelector("[data-slot=calendar-day-items]")).toBeNull());
  });

  it("opens nothing for a day without items", async () => {
    const shell = seed();
    seedItems(shell);
    await ready();
    cell("2026-12-20").focus();
    await userEvent.keyboard("{Enter}");
    expect(page.getByRole("dialog").elements()).toEqual([]);
  });

  it("reaches each chip with Tab, in the order of the days, and passes the days that are not tab stops", async () => {
    const shell = seed();
    seedItems(shell);
    await ready();
    cell("2026-12-02").focus();
    await userEvent.tab();
    expect(document.activeElement?.getAttribute("aria-label")).toBe("Finished, Done");
    await userEvent.tab();
    expect(document.activeElement?.getAttribute("aria-label")).toBe("Starts on the third, To do");
    expect(getComputedStyle(document.activeElement as Element).boxShadow).not.toBe("none");
  });

  it("shows the focus on a day as an inset brand ring", async () => {
    const shell = seed();
    seedItems(shell);
    await ready();
    cell("2026-12-16").focus();
    await userEvent.keyboard("{ArrowRight}");
    const next = document.activeElement as HTMLElement;
    expect(next).toBe(cell("2026-12-17"));
    expect(next.matches(":focus-visible")).toBe(true);
    const ring = getComputedStyle(next).boxShadow;
    expect(ring).toContain("inset");
    expect(ring).toContain("0px 0px 0px 2px");
  });

  it("lists the calendar's shortcuts under ?", async () => {
    const shell = seed();
    seedItems(shell);
    await ready();
    cell("2026-12-16").focus();
    await userEvent.keyboard("?");
    await expect.element(dialog()).toBeInTheDocument();
    await expect.element(dialog().getByText("Calendar", { exact: true })).toBeInTheDocument();
    for (const title of ["Previous day", "Next day", "First day of the week", "Next month or week", "Open the day's items"]) {
      await expect.element(dialog().getByText(title, { exact: true })).toBeInTheDocument();
    }
  });

  it("leaves g then l to the shortcut layer, which goes to the list", async () => {
    const shell = seed();
    seedItems(shell);
    const { router } = await ready();
    cell("2026-12-16").focus();
    await userEvent.keyboard("g");
    await userEvent.keyboard("l");
    await vi.waitFor(() => expect(router.state.location.pathname).toBe("/projects/p1/list"));
  });

  it("goes to the calendar from the list with g then c and from the palette", async () => {
    const shell = seed();
    seedItems(shell);
    const { router } = await renderApp("/projects/p1/list");
    await expect.element(page.getByRole("button", { name: named("Due on the tenth") })).toBeInTheDocument();
    await userEvent.keyboard("g");
    await userEvent.keyboard("c");
    await vi.waitFor(() => expect(router.state.location.pathname).toBe("/projects/p1/calendar"));

    await router.navigate({ to: "/projects/$projectId/board", params: { projectId: "p1" }, search: {} });
    await userEvent.keyboard("{Control>}k{/Control}");
    await page.getByRole("option", { name: /Switch to calendar/ }).click();
    await vi.waitFor(() => expect(router.state.location.pathname).toBe("/projects/p1/calendar"));
  });
});

describe("saved views", () => {
  const filter = encodeURIComponent(JSON.stringify({ v: 1, all: [{ field: "status", is: [DOING] }] }));

  it("saves the calendar's filter as a view of the calendar kind", async () => {
    const shell = seed();
    seedItems(shell);
    await renderApp(`/projects/p1/calendar?filter=${filter}&layout=week&sort=title`);
    await page.getByRole("button", { name: "Save view", exact: true }).click();
    await dialog().getByRole("textbox", { name: "Name" }).fill("Planned");
    await dialog().getByRole("button", { name: "Save view", exact: true }).click();
    await expect
      .element(page.getByRole("group", { name: "Saved view" }).getByText("Planned", { exact: true }))
      .toBeInTheDocument();
    const sent = shell
      .callsOf("core_execute:create_view")
      .map((call) => (call.payload as { command: unknown }).command);
    expect(sent).toEqual([
      {
        type: "create_view",
        name: "Planned",
        kind: "calendar",
        scope: { type: "project", project: "p1" },
        filter: { type: "and", value: [{ type: "predicate", value: { type: "status", statuses: [DOING] } }] },
        sort: [],
        group_by: null,
        columns: [],
      },
    ]);
  });

  it("opens a calendar view from the sidebar on the calendar, with its filter", async () => {
    const shell = seed();
    seedItems(shell);
    shell.state.views.push(
      savedView("v1", "Planned", {
        kind: "calendar",
        scope: { type: "project", project: "p1" },
        filter: { type: "and", value: [{ type: "predicate", value: { type: "status", statuses: [DOING] } }] },
      }),
    );
    const { router } = await renderApp("/projects/p1/list");
    await page.getByRole("link", { name: "Planned", exact: true }).click();
    await vi.waitFor(() => expect(router.state.location.pathname).toBe("/projects/p1/calendar"));
    expect(router.state.location.search).toMatchObject({ view: "v1" });
    await expect.element(page.getByRole("button", { name: named("Across a week") }).first()).toBeInTheDocument();
    expect(chipTitles().filter((title) => title !== "Across a week")).toEqual([]);
    expect(page.getByText("Modified").elements()).toEqual([]);
  });

  it("does not show a view of another kind on the calendar", async () => {
    const shell = seed();
    seedItems(shell);
    shell.state.views.push(savedView("v1", "A list", { scope: { type: "project", project: "p1" } }));
    await renderApp("/projects/p1/calendar?view=v1");
    await expect.element(page.getByText("This view cannot be shown here.")).toBeInTheDocument();
  });
});

function addOne(day: string): string {
  const next = new Date(`${day}T00:00:00Z`);
  next.setUTCDate(next.getUTCDate() + 1);
  return next.toISOString().slice(0, 10);
}
