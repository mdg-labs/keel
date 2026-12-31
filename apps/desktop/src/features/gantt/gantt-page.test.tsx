import { clearMocks } from "@tauri-apps/api/mocks";
import { Gantt } from "dhtmlx-gantt";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { readLastOpen } from "@/features/shell/device-state";
import { renderApp } from "@/features/shell/render-app";
import type { Filter_Serialize } from "@/lib/bindings.gen";
import { installMatchMedia } from "@/test/match-media";
import { refuse, savedView } from "@/test/mock-core";
import { setViewport } from "@/test/viewport";
import {
  addItem,
  barIds,
  DOING,
  NOW,
  resetKeys,
  rowIds,
  seed,
  seedOutline,
  untilDrawn,
} from "./test-support";

const dialog = () => page.getByRole("dialog");
const count = () => document.querySelector("[data-slot=toolbar-start] [data-slot=count]")?.textContent;
const scales = () => [...document.querySelectorAll(".gantt_scale_cell")].map((cell) => cell.textContent);
const horizontal = () => document.querySelector<HTMLElement>(".gantt_hor_scroll") as HTMLElement;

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

/**
 * Refuses the `items` queries `match` selects once `fail` is called: the counts of dated items ask
 * for a page of one, the rows of the chart for pages of 1,000. Call it after `seed`.
 */
function refuseItems(match: (query: { filter: unknown; page?: { limit?: number } }) => boolean) {
  const internals = (
    window as unknown as {
      __TAURI_INTERNALS__: { invoke: (command: string, args: unknown, options: unknown) => Promise<unknown> };
    }
  ).__TAURI_INTERNALS__;
  const invoke = internals.invoke;
  let failing = false;
  internals.invoke = async (command, args, options) => {
    const query =
      command === "core_query"
        ? (args as { query: { type: string; filter: unknown; page?: { limit?: number } } }).query
        : null;
    if (failing && query?.type === "items" && match(query)) {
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

async function ready(path = "/projects/p1/gantt") {
  const app = await renderApp(path);
  await untilDrawn(() => expect(rowIds().length).toBeGreaterThan(0));
  return app;
}

describe("reaching the Gantt chart", () => {
  it("is the fourth page of the view switch, and the last-open memory knows it", async () => {
    const shell = seed();
    seedOutline(shell);
    const { router } = await renderApp("/projects/p1/list");
    const views = page.getByRole("navigation", { name: "View" });
    await views.getByRole("link", { name: "Gantt" }).click();
    await vi.waitFor(() => expect(router.state.location.pathname).toBe("/projects/p1/gantt"));
    await expect.element(views.getByRole("link", { name: "Gantt" })).toHaveAttribute("aria-current", "page");
    await vi.waitFor(() => expect(readLastOpen()).toEqual({ projectId: "p1", view: "gantt" }));
    expect([...document.querySelectorAll("[aria-label=View] a")].map((link) => link.textContent)).toEqual([
      "List",
      "Board",
      "Calendar",
      "Gantt",
    ]);
  });

  it("is where / goes when it was open last, and where the palette and g then t go", async () => {
    const shell = seed();
    seedOutline(shell);
    window.localStorage.setItem("keel.last-open", JSON.stringify({ projectId: "p1", view: "gantt" }));
    const { router } = await renderApp("/");
    await vi.waitFor(() => expect(router.state.location.pathname).toBe("/projects/p1/gantt"));

    await router.navigate({ to: "/projects/$projectId/list", params: { projectId: "p1" }, search: {} });
    await expect.element(page.getByRole("button", { name: "Launch", exact: true })).toBeInTheDocument();
    await userEvent.keyboard("g");
    await userEvent.keyboard("t");
    await vi.waitFor(() => expect(router.state.location.pathname).toBe("/projects/p1/gantt"));

    await router.navigate({ to: "/projects/$projectId/board", params: { projectId: "p1" }, search: {} });
    await userEvent.keyboard("{Control>}k{/Control}");
    await page.getByRole("option", { name: /Switch to Gantt/ }).click();
    await vi.waitFor(() => expect(router.state.location.pathname).toBe("/projects/p1/gantt"));
  });

  it("keeps the Gantt chart when the project is switched", async () => {
    const shell = seed();
    seedOutline(shell);
    const { router } = await ready();
    await page.getByRole("button", { name: "Keel", exact: true }).click();
    await page.getByRole("menuitem", { name: /Website/ }).click();
    await vi.waitFor(() => expect(router.state.location.pathname).toBe("/projects/p2/gantt"));
  });

  it("lists the keys of the rows under ?", async () => {
    const shell = seed();
    seedOutline(shell);
    await ready();
    await userEvent.keyboard("?");
    await expect.element(dialog()).toBeInTheDocument();
    await expect.element(dialog().getByText("Gantt", { exact: true })).toBeInTheDocument();
    await expect.element(dialog().getByText("Switch to Gantt", { exact: true })).toBeInTheDocument();
  });
});

describe("the scale", () => {
  it("leaves the chart's own controls out of the tab order, apart from the focused row", async () => {
    const shell = seed();
    seedOutline(shell);
    await ready();
    (page.getByRole("button", { name: "New item", exact: true }).element() as HTMLElement).focus();
    const chart = document.querySelector(".keel-gantt") as HTMLElement;
    const inside: (string | null)[] = [];
    for (let step = 0; step < 6; step += 1) {
      await userEvent.tab();
      const active = document.activeElement as HTMLElement;
      if (chart.contains(active)) inside.push(active.getAttribute("aria-label"));
    }
    expect(inside).toEqual(["KEEL-1 Later"]);
  });

  it("is the week, and Day and Month change the header line and the URL", async () => {
    const shell = seed();
    seedOutline(shell);
    const { router } = await ready();
    const scale = page.getByRole("radiogroup", { name: "Timeline scale" });
    await expect.element(scale.getByRole("radio", { name: "Week" })).toBeChecked();
    await vi.waitFor(() => expect(horizontal().scrollLeft).toBeGreaterThan(0));
    const weeks = scales();
    expect(weeks.every((label) => /^[A-Z][a-z]{2} \d+$/.test(label ?? ""))).toBe(true);

    await scale.getByRole("radio", { name: "Day" }).click();
    await vi.waitFor(() => expect(router.state.location.search.scale).toBe("day"));
    await vi.waitFor(() => expect(scales().length).toBeGreaterThan(weeks.length));
    expect(rowIds()).toHaveLength(6);
    // The timeline stays where it was: the days around the ones it showed are the ones drawn.
    await vi.waitFor(() => expect(scales()).toContain("Dec 6"));
    expect(scales()).not.toContain("Nov 20");

    await scale.getByRole("radio", { name: "Month" }).click();
    await vi.waitFor(() => expect(router.state.location.search.scale).toBe("month"));
    await vi.waitFor(() => expect(scales()).toContain("Dec 2026"));

    await scale.getByRole("radio", { name: "Week" }).click();
    await vi.waitFor(() => expect(router.state.location.search.scale).toBeUndefined());
    await vi.waitFor(() => expect(scales()).toContain("Dec 14"));
    expect(scales()).not.toContain("Dec 2026");
  });

  it("is read from the URL, and changes no data", async () => {
    const shell = seed();
    seedOutline(shell);
    await ready("/projects/p1/gantt?scale=month");
    await expect
      .element(page.getByRole("radiogroup", { name: "Timeline scale" }).getByRole("radio", { name: "Month" }))
      .toBeChecked();
    await vi.waitFor(() => expect(scales()).toContain("Dec 2026"));
    expect(shell.callsOf("core_execute")).toEqual([]);
  });

  it("scrolls the timeline to today with Today", async () => {
    const shell = seed();
    seedOutline(shell);
    await ready();
    await vi.waitFor(() => expect(horizontal().scrollLeft).toBeGreaterThan(0));
    const atToday = horizontal().scrollLeft;
    horizontal().scrollLeft = 0;
    await vi.waitFor(() => expect(horizontal().scrollLeft).toBe(0));
    await page.getByRole("button", { name: "Today", exact: true }).click();
    await vi.waitFor(() => expect(horizontal().scrollLeft).toBe(atToday));
  });

  it("keeps Today and the scale as tab stops of the toolbar, before the filter", async () => {
    const shell = seed();
    seedOutline(shell);
    await ready();
    (page.getByRole("link", { name: "Gantt" }).element() as HTMLElement).focus();
    const names: (string | null)[] = [];
    for (let step = 0; step < 3; step += 1) {
      await userEvent.tab();
      const active = document.activeElement as HTMLElement;
      names.push(active.getAttribute("aria-label") ?? active.textContent);
    }
    expect(names).toEqual(["Week", "Today", "Filter"]);
  });
});

describe("the filter", () => {
  const filter = encodeURIComponent(JSON.stringify({ v: 1, all: [{ field: "status", is: [DOING] }] }));

  it("shows only the items that match, asked for with the project and the conditions", async () => {
    const shell = seed();
    seedOutline(shell);
    await ready(`/projects/p1/gantt?filter=${filter}`);
    await untilDrawn(() => expect(rowIds()).toEqual(["t1"]));
    expect(count()).toBe("1 item");

    const asked = shell
      .callsOf("core_query:items")
      .map((call) => (call.payload as { query: { filter: { value: Filter_Serialize[] } } }).query.filter.value);
    const read = asked.find((parts) => parts.every((part) => part.type === "predicate"));
    expect(read).toContainEqual({ type: "predicate", value: { type: "status", statuses: [DOING] } });
    expect(read).toContainEqual({ type: "predicate", value: { type: "project", projects: ["p1"] } });
  });

  it("says that nothing matches, not that nothing is dated, and clears the filter", async () => {
    const shell = seed();
    seedOutline(shell);
    const none = encodeURIComponent(JSON.stringify({ v: 1, all: [{ field: "status", is: ["gone"] }] }));
    const { router } = await renderApp(`/projects/p1/gantt?filter=${none}`);
    await expect.element(page.getByText("Nothing matches the filter", { exact: true })).toBeInTheDocument();
    expect(page.getByText("No dated items").elements()).toEqual([]);
    expect(document.querySelector(".gantt_container")).toBeNull();
    await page.getByRole("button", { name: "Clear filters", exact: true }).first().click();
    await vi.waitFor(() => expect(router.state.location.search.filter).toBeUndefined());
    await untilDrawn(() => expect(rowIds()).toHaveLength(6));
  });
});

describe("saved views", () => {
  const filter = encodeURIComponent(JSON.stringify({ v: 1, all: [{ field: "status", is: [DOING] }] }));

  it("saves the filter as a view of the Gantt kind, and nothing of the scale or the list's sort", async () => {
    const shell = seed();
    seedOutline(shell);
    await ready(`/projects/p1/gantt?filter=${filter}&scale=day&sort=title`);
    await page.getByRole("button", { name: "Save view", exact: true }).click();
    await dialog().getByRole("textbox", { name: "Name" }).fill("Roadmap");
    await dialog().getByRole("button", { name: "Save view", exact: true }).click();
    await expect
      .element(page.getByRole("group", { name: "Saved view" }).getByText("Roadmap", { exact: true }))
      .toBeInTheDocument();
    const sent = shell.callsOf("core_execute:create_view").map((call) => (call.payload as { command: unknown }).command);
    expect(sent).toEqual([
      {
        type: "create_view",
        name: "Roadmap",
        kind: "gantt",
        scope: { type: "project", project: "p1" },
        filter: { type: "and", value: [{ type: "predicate", value: { type: "status", statuses: [DOING] } }] },
        sort: [],
        group_by: null,
        columns: [],
      },
    ]);
  });

  it("opens a Gantt view from the sidebar on the Gantt chart, with its filter", async () => {
    const shell = seed();
    seedOutline(shell);
    shell.state.views.push(
      savedView("v1", "Roadmap", {
        kind: "gantt",
        scope: { type: "project", project: "p1" },
        filter: { type: "and", value: [{ type: "predicate", value: { type: "status", statuses: [DOING] } }] },
      }),
    );
    const { router } = await renderApp("/projects/p1/list");
    await page.getByRole("link", { name: "Roadmap", exact: true }).click();
    await vi.waitFor(() => expect(router.state.location.pathname).toBe("/projects/p1/gantt"));
    expect(router.state.location.search).toMatchObject({ view: "v1" });
    await untilDrawn(() => expect(rowIds()).toEqual(["t1"]));
    expect(page.getByText("Modified").elements()).toEqual([]);
  });

  it("does not show a view of another kind on the Gantt chart", async () => {
    const shell = seed();
    seedOutline(shell);
    shell.state.views.push(savedView("v1", "A list", { scope: { type: "project", project: "p1" } }));
    await renderApp("/projects/p1/gantt?view=v1");
    await expect.element(page.getByText("This view cannot be shown here.")).toBeInTheDocument();
  });
});

describe("loading, empty and failed", () => {
  it("shows skeleton rows and bars only after 200 ms, then the chart", async () => {
    const shell = seed();
    seedOutline(shell);
    let release = () => {};
    shell.state.gates.set(
      "core_query:items",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderApp("/projects/p1/gantt");
    await expect.element(page.getByRole("link", { name: "Gantt" })).toHaveAttribute("aria-current", "page");
    expect(document.querySelector("[data-slot=gantt-skeleton]")).toBeNull();
    await expect.element(page.getByRole("status", { name: "Loading timeline" })).toBeInTheDocument();
    expect(document.querySelectorAll("[data-slot=gantt-skeleton] [data-slot=skeleton]").length).toBeGreaterThan(10);
    expect(rowIds()).toEqual([]);
    expect(count()).toBeUndefined();
    release();
    await untilDrawn(() => expect(rowIds()).toHaveLength(6));
    expect(document.querySelector("[data-slot=gantt-skeleton]")).toBeNull();
  });

  it("says that no item has a date, and offers no chart", async () => {
    const shell = seed();
    addItem(shell, { id: "a", title: "Undated" });
    await renderApp("/projects/p1/gantt");
    await expect.element(page.getByText("No dated items", { exact: true })).toBeInTheDocument();
    await expect
      .element(page.getByText("Give an item a start or a due date to see it on the timeline."))
      .toBeInTheDocument();
    expect(document.querySelector(".gantt_container")).toBeNull();
    await expect.element(page.getByRole("button", { name: "Today", exact: true })).toBeDisabled();
  });

  it("shows the error with the core's message and a retry, and never an empty chart", async () => {
    const shell = seed();
    seedOutline(shell);
    shell.state.failNext.set(
      "core_query:items",
      refuse({ kind: "storage", message: "storage: the index is not readable" }),
    );
    await renderApp("/projects/p1/gantt");
    await expect.element(page.getByText("The timeline could not be loaded", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText("storage: the index is not readable")).toBeInTheDocument();
    expect(page.getByText("No dated items").elements()).toEqual([]);
    expect(document.querySelector(".gantt_container")).toBeNull();
    await page.getByRole("button", { name: "Try again", exact: true }).click();
    await untilDrawn(() => expect(rowIds()).toHaveLength(6));
  });

  it("keeps the chart, and says so, when a refresh fails after it was shown", async () => {
    const shell = seed();
    seedOutline(shell);
    await ready();
    await untilDrawn(() => expect(rowIds()).toHaveLength(6));
    shell.state.failNext.set(
      "core_query:items",
      refuse({ kind: "storage", message: "storage: the index is busy" }),
    );
    await shell.emitChange([{ type: "item", id: "t1" }]);
    await expect.element(page.getByText("The timeline could not be refreshed", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText("storage: the index is busy")).toBeInTheDocument();
    expect(rowIds()).toHaveLength(6);
    expect(barIds()).toHaveLength(5);

    await page.getByRole("button", { name: "Try again", exact: true }).click();
    await expect.element(page.getByText("The timeline could not be refreshed")).not.toBeInTheDocument();
    expect(rowIds()).toHaveLength(6);
  });

  it("does not say there are no dated items from a count it could not refresh, and draws the rows it read", async () => {
    const shell = seed();
    const item = addItem(shell, { id: "a", title: "Dated since" });
    const counts = refuseItems((query) => query.page?.limit === 1);
    await renderApp("/projects/p1/gantt");
    await expect.element(page.getByText("No dated items", { exact: true })).toBeInTheDocument();

    item.due_date = "2026-12-11";
    counts.fail();
    await shell.emitChange([{ type: "item", id: "a" }]);
    await expect.element(page.getByText("The timeline could not be refreshed", { exact: true })).toBeInTheDocument();
    await untilDrawn(() => expect(rowIds()).toEqual(["a"]));
    expect(page.getByText("No dated items").elements()).toEqual([]);

    counts.recover();
    await page.getByRole("button", { name: "Try again", exact: true }).click();
    await expect.element(page.getByText("The timeline could not be refreshed")).not.toBeInTheDocument();
    expect(rowIds()).toEqual(["a"]);
  });

  it("does not say that nothing matches the filter from a count it could not refresh, and draws the rows it read", async () => {
    const shell = seed();
    const item = addItem(shell, { id: "a", title: "Moves on", start: "2026-12-10", due: "2026-12-11" });
    addItem(shell, { id: "b", title: "Stays", start: "2026-12-12", due: "2026-12-13" });
    const filter = encodeURIComponent(JSON.stringify({ v: 1, all: [{ field: "status", is: [DOING] }] }));
    // Only the count of the dated items that match the filter fails: the count of every dated item still answers.
    const counts = refuseItems((query) => query.page?.limit === 1 && JSON.stringify(query.filter).includes('"type":"status"'));
    await renderApp(`/projects/p1/gantt?filter=${filter}`);
    await expect.element(page.getByText("Nothing matches the filter", { exact: true })).toBeInTheDocument();

    item.status = DOING;
    counts.fail();
    await shell.emitChange([{ type: "item", id: "a" }]);
    await expect.element(page.getByText("The timeline could not be refreshed", { exact: true })).toBeInTheDocument();
    await untilDrawn(() => expect(rowIds()).toEqual(["a"]));
    expect(page.getByText("Nothing matches the filter").elements()).toEqual([]);

    counts.recover();
    await page.getByRole("button", { name: "Try again", exact: true }).click();
    await expect.element(page.getByText("The timeline could not be refreshed")).not.toBeInTheDocument();
    expect(rowIds()).toEqual(["a"]);
  });

  it("keeps the refresh error beside the empty state when the count that says it is empty was refreshed", async () => {
    const shell = seed();
    addItem(shell, { id: "a", title: "Undated" });
    const range = refuseItems((query) => query.page?.limit === 1000);
    await renderApp("/projects/p1/gantt");
    await expect.element(page.getByText("No dated items", { exact: true })).toBeInTheDocument();

    range.fail();
    await shell.emitChange([{ type: "item", id: "a" }]);
    await expect.element(page.getByText("The timeline could not be refreshed", { exact: true })).toBeInTheDocument();
    expect(page.getByText("No dated items").elements()).toHaveLength(1);

    range.recover();
    await page.getByRole("button", { name: "Try again", exact: true }).click();
    await expect.element(page.getByText("The timeline could not be refreshed")).not.toBeInTheDocument();
    expect(page.getByText("No dated items").elements()).toHaveLength(1);
  });

  it("shows an error, not an empty chart, when the chart cannot be mounted, and mounts it on retry", async () => {
    const shell = seed();
    seedOutline(shell);
    const real = Gantt.getGanttInstance.bind(Gantt);
    const broken = vi.spyOn(Gantt, "getGanttInstance").mockImplementationOnce(() => {
      throw new Error("the chart library failed to start");
    });
    vi.spyOn(console, "error").mockImplementation(() => {});
    await renderApp("/projects/p1/gantt");
    await expect.element(page.getByText("The timeline could not be loaded", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText("the chart library failed to start")).toBeInTheDocument();
    expect(document.querySelector(".gantt_container")).toBeNull();
    await expect.element(page.getByRole("button", { name: "Today", exact: true })).toBeDisabled();

    broken.mockImplementation(real);
    await page.getByRole("button", { name: "Try again", exact: true }).click();
    await untilDrawn(() => expect(rowIds()).toHaveLength(6));
    await expect.element(page.getByRole("button", { name: "Today", exact: true })).toBeEnabled();
  });
});
