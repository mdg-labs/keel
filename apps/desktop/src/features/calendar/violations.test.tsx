// The mark of a violated dependency on the calendar's chips (docs/design.md section 6.11): the
// warning icon next to the key, the tooltip that names the predecessors and the name of the chip.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { dependency } from "@/features/item-detail/dependencies/test-seed";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node, person, refuse, workflow } from "@/test/mock-core";
import { emulateDatePredicates } from "./test-core";
import { startsBeforeText } from "./violations";

type Shell = ReturnType<typeof installMockCore>;

/** Wednesday 16 December 2026, the day the clock stands on. */
const NOW = new Date(2026, 11, 16, 12, 0, 0);

function task(shell: Shell, id: string, key: string, title: string, start: string | null, due: string | null) {
  const item = node(id, "task", key, title);
  item.status = "s-todo";
  item.start_date = start;
  item.due_date = due;
  item.rank = key.padStart(8, "0");
  shell.state.items.push(item);
}

/**
 * `a` (KEEL-1, due 5 December) and `e` (KEEL-5, due 6 December) come first. `b` (KEEL-2) starts
 * on the 8th: kept. `c` (KEEL-3) starts on the 4th and `d` (KEEL-4) on the 5th, the day `a` is
 * due: both violated, `c` against `a` and `e`. `f` (KEEL-6) has no dates and `g` (KEEL-7) starts
 * after it: unscheduled.
 */
function seed() {
  const shell = installMockCore();
  emulateDatePredicates();
  const project = node("p1", "project", "KEEL", "Keel");
  project.workflow = "w1";
  shell.state.projects.push(project);
  shell.state.workflows.push(workflow("w1", [{ id: "s-todo", name: "To do", category: "todo", color: "#6b7280" }]));
  shell.state.people.push(person("u1", "Ada Lovelace"));
  task(shell, "a", "KEEL-1", "Design", "2026-12-01", "2026-12-05");
  task(shell, "b", "KEEL-2", "Build", "2026-12-08", "2026-12-12");
  task(shell, "c", "KEEL-3", "Review", "2026-12-04", "2026-12-09");
  task(shell, "d", "KEEL-4", "Docs", "2026-12-05", "2026-12-11");
  task(shell, "e", "KEEL-5", "Spec", "2026-12-02", "2026-12-06");
  task(shell, "f", "KEEL-6", "Open", null, null);
  task(shell, "g", "KEEL-7", "After open", "2026-12-10", null);
  shell.state.dependencies.push(
    dependency("dep1", "a", "b"),
    dependency("dep2", "a", "c"),
    dependency("dep3", "a", "d"),
    dependency("dep4", "e", "c"),
    dependency("dep5", "f", "g"),
  );
  return shell;
}

const chipOf = (id: string) => document.querySelector<HTMLElement>(`[data-slot=calendar-chip][data-item-id="${id}"]`);
const markOf = (id: string) => chipOf(id)?.querySelector<HTMLElement>("[data-slot=calendar-chip-violation]") ?? null;
const mounted = (id: string) => expect.poll(() => chipOf(id)).not.toBeNull();

/** The computed colour a token resolves to, read off a probe so that colour spaces compare equal. */
function tokenColor(token: string): string {
  const probe = document.createElement("div");
  probe.style.color = `var(--${token})`;
  document.body.append(probe);
  const color = getComputedStyle(probe).color;
  probe.remove();
  return color;
}

beforeEach(async () => {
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
  window.localStorage.clear();
});

describe.each([
  ["month", "/projects/p1/calendar"],
  ["week", "/projects/p1/calendar?layout=week&date=2026-12-09"],
] as const)("the %s layout", (_layout, path) => {
  it("marks the chip of the successor of a violated dependency and no other, next to its key", async () => {
    seed();
    await renderApp(path);
    await mounted("g");
    await expect.poll(() => markOf("c")).not.toBeNull();
    expect(markOf("d")).not.toBeNull();
    // A kept dependency's successor, an unscheduled one's, and the predecessors have none.
    for (const id of ["a", "b", "e", "g"]) expect(markOf(id), id).toBeNull();
    const mark = markOf("c") as HTMLElement;
    expect(mark.getBoundingClientRect().width).toBe(12);
    expect(mark.getBoundingClientRect().height).toBe(12);
    expect(getComputedStyle(mark).color).toBe(tokenColor("destructive"));
    expect(mark.nextElementSibling?.getAttribute("data-slot")).toBe("item-key");
  });

  it("names every predecessor the item starts before in the mark and in the name of the chip", async () => {
    seed();
    await renderApp(path);
    await expect.poll(() => markOf("c")).not.toBeNull();
    const both = `${startsBeforeText("KEEL-1")}, ${startsBeforeText("KEEL-5")}`;
    expect(markOf("c")?.getAttribute("aria-label")).toBe(both);
    expect(chipOf("c")?.getAttribute("aria-label")).toBe(`Review, To do, overdue, ${both}`);
    expect(chipOf("d")?.getAttribute("aria-label")).toBe("Docs, To do, overdue, Starts before KEEL-1 is due");
    expect(chipOf("b")?.getAttribute("aria-label")).toBe("Build, To do, overdue");
    expect(chipOf("g")?.getAttribute("aria-label")).toBe("After open, To do");
  });

  it("says why in the tooltip, a line for each predecessor", async () => {
    seed();
    await renderApp(path);
    await expect.poll(() => markOf("c")).not.toBeNull();
    await page.getByRole("button", { name: /^Review,/ }).first().hover();
    await expect
      .poll(() => [...document.querySelectorAll("[data-slot=tooltip-popup] span.block")].map((line) => line.textContent))
      .toEqual(["Starts before KEEL-1 is due", "Starts before KEEL-5 is due"]);
  });

  it("follows the dependencies and the dates without a remount", async () => {
    const shell = seed();
    await renderApp(path);
    await expect.poll(() => markOf("c")).not.toBeNull();
    const grid = document.querySelector("[role=grid]");

    // A dependency another process added marks `b`, which starts before `d` is due.
    shell.state.dependencies.push(dependency("dep6", "d", "b"));
    await shell.emitChange([{ type: "dependency", id: "dep6" }]);
    await expect.poll(() => markOf("b")?.getAttribute("aria-label")).toBe("Starts before KEEL-4 is due");

    // A date moved elsewhere ends the violation: `c` starts after `a` and `e` are due.
    const moved = shell.state.items.find((item) => item.id === "c");
    if (moved) moved.start_date = "2026-12-07";
    await shell.emitChange([{ type: "item", id: "c" }]);
    await expect.poll(() => markOf("c")).toBeNull();

    // A dependency removed elsewhere takes its mark away.
    for (const row of shell.state.dependencies) {
      if (row.id === "dep3") row.tombstone = { deleted_at: 1, deleted_by: "u1" };
    }
    await shell.emitChange([{ type: "dependency", id: "dep3" }]);
    await expect.poll(() => markOf("d")).toBeNull();
    expect(markOf("b")).not.toBeNull();
    expect(document.querySelector("[role=grid]")).toBe(grid);
  });
});

describe("a dependencies read that fails", () => {
  it("says so, never draws it as no violation, and marks the chips once it is read again", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_query:list_dependencies",
      refuse({ kind: "storage", message: "storage: the index is busy" }),
    );
    await renderApp("/projects/p1/calendar");
    await mounted("c");
    await expect.element(page.getByText("The dependencies could not be loaded", { exact: true })).toBeInTheDocument();
    expect(markOf("c")).toBeNull();
    await page.getByRole("button", { name: "Try again", exact: true }).click();
    await expect.poll(() => markOf("c")).not.toBeNull();
    expect(page.getByText("The dependencies could not be loaded", { exact: true }).elements()).toHaveLength(0);
  });
});
