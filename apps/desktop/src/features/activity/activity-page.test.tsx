// The page lays out under the app's stylesheet, as it does in the window.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { change, entry, fields, GONE, people, workflows } from "@/features/history/test-fixtures";
import { HISTORY_PAGE_SIZE } from "@/features/history/use-history-pages";
import { renderApp } from "@/features/shell/render-app";
import type { HistoryEntry_Serialize } from "@/lib/bindings.gen";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node, refuse } from "@/test/mock-core";
import { dayLabel, groupByDay, localDay } from "./day-groups";
import { sinceTimestamp } from "./since-filter";

type Core = ReturnType<typeof installMockCore>;

/** A core with the project `p1`, the item `i1` ("KEEL-1 Write the docs") and the names entries refer to. */
function seed(): Core {
  const core = installMockCore();
  core.state.projects.push(node("p1", "project", "KEEL", "Keel"));
  core.state.items.push(node("i1", "task", "KEEL-1", "Write the docs"));
  core.state.workflows.push(...workflows());
  core.state.people.push(...people());
  core.state.fields.push(...fields());
  return core;
}

/** An entry of the item `i1` that renamed it, `at` the local time given. */
function rename(title: string, at: Date, node = "i1"): HistoryEntry_Serialize {
  return entry("update_item", [change("title", null, title)], { ts: at.getTime() }, node);
}

const text = (value: string) => page.getByText(value, { exact: true });
const loadOlder = () => page.getByRole("button", { name: "Load older" });
const activityQueries = (core: Core) =>
  core.callsOf("core_query:activity").map((call) => (call.payload as { query: Record<string, unknown> }).query);

beforeEach(() => {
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

describe("the days of the feed", () => {
  it("puts two entries on either side of local midnight into different groups", () => {
    const before = rename("Late", new Date(2026, 2, 10, 23, 59));
    const after = rename("Early", new Date(2026, 2, 11, 0, 1));
    const groups = groupByDay([after, before]);
    expect(groups.map((group) => group.day)).toEqual(["2026-03-11", "2026-03-10"]);
    expect(groups.map((group) => group.entries)).toEqual([[after], [before]]);
    expect(localDay(new Date(2026, 2, 10, 0, 0).getTime())).toBe("2026-03-10");
    expect(localDay(new Date(2026, 2, 10, 23, 59, 59).getTime())).toBe("2026-03-10");
  });

  it("names today and yesterday, and any other day by its date", () => {
    const now = new Date(2026, 2, 11, 12, 0).getTime();
    const label = (at: Date) => dayLabel(groupByDay([rename("x", at)])[0]!, now, "en-US");
    expect(label(new Date(2026, 2, 11, 0, 1))).toBe("Today");
    expect(label(new Date(2026, 2, 10, 23, 59))).toBe("Yesterday");
    expect(label(new Date(2026, 2, 9, 12, 0))).toBe("Monday, March 9");
    expect(label(new Date(2025, 11, 31, 12, 0))).toBe("Wednesday, December 31, 2025");
  });

  it("shows a heading and a timeline for each local day on the page", async () => {
    const core = seed();
    core.state.activity.push(
      rename("Late", new Date(2026, 2, 10, 23, 59)),
      rename("Early", new Date(2026, 2, 11, 0, 1)),
    );
    await renderApp("/activity");
    await expect.element(text("Title: Late")).toBeInTheDocument();
    const days = [...document.querySelectorAll("[data-slot=activity-day]")];
    expect(days).toHaveLength(2);
    expect(days.map((day) => day.querySelector("time")?.getAttribute("datetime"))).toEqual([
      "2026-03-11",
      "2026-03-10",
    ]);
    expect(days.map((day) => day.textContent)).toEqual([
      expect.stringContaining("Title: Early"),
      expect.stringContaining("Title: Late"),
    ]);
    expect(days.every((day) => day.querySelectorAll("[data-slot=history-entry]").length === 1)).toBe(true);
  });
});

describe("the since filter", () => {
  it("works out each period at the start of a local day, and none for all", () => {
    const now = new Date(2026, 2, 11, 15, 30).getTime();
    expect(sinceTimestamp("today", now)).toBe(new Date(2026, 2, 11).getTime());
    expect(sinceTimestamp("week", now)).toBe(new Date(2026, 2, 5).getTime());
    expect(sinceTimestamp("month", now)).toBe(new Date(2026, 1, 10).getTime());
    expect(sinceTimestamp("all", now)).toBeNull();
  });

  it("sends the timestamp of the chosen period, and none for all, and shows the entries from then on", async () => {
    vi.useFakeTimers({ toFake: ["Date"], now: new Date(2026, 2, 11, 15, 30) });
    const core = seed();
    core.state.activity.push(
      rename("Today", new Date(2026, 2, 11, 9, 0)),
      rename("Last week", new Date(2026, 2, 5, 9, 0)),
      rename("Last month", new Date(2026, 1, 10, 9, 0)),
      rename("Long ago", new Date(2026, 1, 9, 23, 0)),
    );
    await renderApp("/activity");
    await expect.element(text("Showing 4 of 4")).toBeInTheDocument();
    expect(activityQueries(core)[0]).not.toHaveProperty("since");

    const choose = async (name: string, total: number, since: number) => {
      await page.getByRole("button", { name, exact: true }).click();
      await expect.element(text(`Showing ${total} of ${total}`)).toBeInTheDocument();
      expect(activityQueries(core).at(-1)!.since).toBe(since);
    };
    await choose("Today", 1, new Date(2026, 2, 11).getTime());
    await choose("7 days", 2, new Date(2026, 2, 5).getTime());
    await choose("30 days", 3, new Date(2026, 1, 10).getTime());
    await page.getByRole("button", { name: "All", exact: true }).click();
    await expect.element(text("Showing 4 of 4")).toBeInTheDocument();
    await expect
      .element(page.getByRole("button", { name: "All", exact: true }))
      .toHaveAttribute("aria-pressed", "true");
  });

  it("keeps the chosen period when it is pressed again", async () => {
    const core = seed();
    core.state.activity.push(rename("Now", new Date()));
    await renderApp("/activity");
    await page.getByRole("button", { name: "7 days", exact: true }).click();
    await expect.element(text("Title: Now")).toBeInTheDocument();
    const asked = activityQueries(core).length;
    await page.getByRole("button", { name: "7 days", exact: true }).click();
    await expect
      .element(page.getByRole("button", { name: "7 days", exact: true }))
      .toHaveAttribute("aria-pressed", "true");
    expect(activityQueries(core)).toHaveLength(asked);
    expect(typeof activityQueries(core).at(-1)!.since).toBe("number");
  });
});

describe("what an entry is about", () => {
  it("links a live item to its detail panel through the item parameter", async () => {
    const core = seed();
    core.state.activity.push(rename("Write the docs now", new Date()));
    const { router } = await renderApp("/activity");
    const link = page.getByRole("link", { name: "KEEL-1 Write the docs", exact: true });
    await expect.element(link).toBeInTheDocument();
    await link.click();
    expect(router.state.location.pathname).toBe("/activity");
    expect(router.state.location.search).toMatchObject({ item: "i1" });
  });

  it("shows a deleted item as text with its deletion marked, and a project as text", async () => {
    const core = seed();
    const gone = node("i2", "task", "KEEL-2", "Old plan");
    gone.tombstone = { deleted_at: 0, deleted_by: "u1" };
    core.state.items.push(gone);
    core.state.activity.push(
      rename("Old plan", new Date(2026, 2, 11, 10, 0), "i2"),
      entry("create_item", [change("title", null, "Keel")], { ts: new Date(2026, 2, 11, 9, 0).getTime() }, "p1"),
    );
    await renderApp("/activity");
    await expect.element(text("KEEL-2 Old plan (deleted)")).toBeInTheDocument();
    await expect.element(text("Keel")).toBeInTheDocument();
    expect(document.querySelectorAll("[data-slot=history-entry] a")).toHaveLength(0);
  });

  it("shows an unplaced entry in the neutral form, without its raw changes", async () => {
    const core = seed();
    core.state.activity.push(
      entry("unknown", [change("commit", null, "container too deep")], {
        entity: { type: "unplaced" },
        ts: new Date(2026, 2, 11, 9, 0).getTime(),
      }),
    );
    await renderApp("/activity");
    await expect.element(text("other changes")).toBeInTheDocument();
    expect(document.querySelector("[data-slot=history-entry] p")?.textContent).toBe(
      "Unknown command \u00b7 other changes",
    );
    expect(document.querySelectorAll("[data-slot=history-entry] a")).toHaveLength(0);
    expect(document.querySelector("[data-slot=history-entry]")?.textContent).not.toContain("container too deep");
  });

  it("names a person, a workflow and a custom field, deleted ones marked", async () => {
    const core = seed();
    const at = new Date(2026, 2, 11, 9, 0).getTime();
    core.state.activity.push(
      entry("update_person", [change("display_name", "A", "B")], { entity: { type: "person", id: GONE }, ts: at }),
      entry("rename_workflow", [change("name", "A", "B")], { entity: { type: "workflow", id: "w1" }, ts: at }),
      entry("rename_field", [change("name", "A", "B")], { entity: { type: "field", id: "f-size" }, ts: at }),
    );
    await renderApp("/activity");
    await expect.element(text("Showing 3 of 3")).toBeInTheDocument();
    const lines = [...document.querySelectorAll("[data-slot=history-entry] > div > p")].map(
      (line) => line.textContent,
    );
    expect(lines.sort()).toEqual([
      "Updated the person \u00b7 person Gone Person (deleted)",
      "field Size \u00b7 name: A \u2192 B",
      "workflow Default \u00b7 name: A \u2192 B",
    ]);
  });
});

describe("an entry of an item", () => {
  it("says a change of one property in one line, after the item it is about", async () => {
    const core = seed();
    core.state.activity.push(
      entry("update_item", [change("priority", "urgent", "high")], { ts: new Date(2026, 2, 11, 9, 0).getTime() }, "i1"),
    );
    await renderApp("/activity");
    await expect.element(page.getByRole("link", { name: "KEEL-1 Write the docs" })).toBeInTheDocument();
    expect(document.querySelector("[data-slot=history-entry] > div > p")?.textContent).toBe(
      "KEEL-1 Write the docs \u00b7 Priority: urgent \u2192 high",
    );
    expect(document.querySelectorAll("[data-slot=history-entry] ul")).toHaveLength(0);
  });
});

describe("the project's item counter", () => {
  /** The two records the core answers for one `create_item`: the project's counter and the item. */
  function creation(at: Date): HistoryEntry_Serialize[] {
    const made = entry("create_item", [change("title", null, "Write the docs")], { ts: at.getTime() }, "i1");
    const counted = { ...made, entity: { type: "node" as const, id: "p1" } };
    return [{ ...counted, changes: [change("next_item_number", 1, 2)] }, made];
  }
  const said = () =>
    [...document.querySelectorAll("[data-slot=history-entry]")].map((shown) =>
      [...shown.querySelectorAll(":scope > div > p, ul > li")].map((line) => line.textContent),
    );

  const at = (minute: number) => new Date(2026, 2, 11, 9, minute);

  it("lists one creation as one entry", async () => {
    const core = seed();
    core.state.activity.push(...creation(at(0)));
    await renderApp("/activity");
    await expect.element(text("Title: Write the docs")).toBeInTheDocument();
    await expect
      .poll(said)
      .toEqual([["Created the item \u00b7 KEEL-1 Write the docs", "Title: Write the docs"]]);
    await expect.element(text("Showing 1 of 1")).toBeInTheDocument();
  });

  it("keeps the rest of an entry that holds the counter too, without the counter", async () => {
    const core = seed();
    const imported = [change("next_item_number", 2, 4), change("title", "Keel", "Keel 2")];
    core.state.activity.push(
      entry("batch", imported, { ts: at(1).getTime() }, "p1"),
      entry("create_project", [change("next_item_number", null, 1)], { ts: at(0).getTime() }, "p1"),
      entry("create_project", [change("next_item_number", null, 1), change("title", null, "Keel")], {
        ts: at(0).getTime(),
      }, "p1"),
    );
    await renderApp("/activity");
    await expect.element(text("Showing 2 of 2")).toBeInTheDocument();
    await expect.poll(said).toEqual([
      ["Keel \u00b7 Title: Keel \u2192 Keel 2"],
      ["Created the project \u00b7 Keel", "Title: Keel"],
    ]);
  });

  it("gives the total as an upper bound while older entries are left to load", async () => {
    const core = seed();
    const creations = HISTORY_PAGE_SIZE;
    for (let minute = 0; minute < creations; minute += 1) core.state.activity.push(...creation(at(minute)));
    const { length } = core.state.activity;
    await renderApp("/activity");
    const entries = () => document.querySelectorAll("[data-slot=history-entry]").length;
    await expect.element(loadOlder()).toBeInTheDocument();
    const first = entries();
    expect(first).toBeLessThan(HISTORY_PAGE_SIZE);
    const left = length - (HISTORY_PAGE_SIZE - first);
    await expect.element(text(`Showing ${first} of up to ${left}`)).toBeInTheDocument();
    await loadOlder().click();
    await expect.element(text(`Showing ${creations} of ${creations}`)).toBeInTheDocument();
    expect(entries()).toBe(creations);
  });

  it("offers the older entries when a whole page holds only counters", async () => {
    const core = seed();
    for (let minute = 1; minute <= HISTORY_PAGE_SIZE; minute += 1) {
      core.state.activity.push(creation(at(minute))[0]!);
    }
    core.state.activity.push(rename("Older", at(0)));
    await renderApp("/activity");
    await expect.element(text("Showing 0 of up to 1")).toBeInTheDocument();
    await expect.element(text("No activity yet")).not.toBeInTheDocument();
    await loadOlder().click();
    await expect.element(text("Title: Older")).toBeInTheDocument();
    await expect.element(text("Showing 1 of 1")).toBeInTheDocument();
  });
});

describe("a dependency entry", () => {
  const added = (at: Date, dependency = "d1") =>
    entry(
      "add_dependency",
      [
        change("from", null, "i1"),
        change("to", null, "i2"),
        change("kind", null, "finish_to_start"),
      ],
      { entity: { type: "dependency", id: dependency }, ts: at.getTime() },
    );
  const removed = (at: Date, dependency = "d1") =>
    entry("remove_dependency", [change("deleted", false, true)], {
      entity: { type: "dependency", id: dependency },
      ts: at.getTime(),
    });
  const lines = () =>
    [...document.querySelectorAll("[data-slot=history-entry] > div > p")].map((line) => line.textContent);
  const link = (name: string) => page.getByRole("link", { name, exact: true });
  const second = () => node("i2", "task", "KEEL-2", "Second");

  it("names both items by key and title, for the entry that added it and the one that removed it", async () => {
    const core = seed();
    const gone = second();
    gone.tombstone = { deleted_at: 0, deleted_by: "u1" };
    core.state.items.push(gone);
    core.state.activity.push(added(new Date(2026, 2, 11, 9, 0)), removed(new Date(2026, 2, 11, 10, 0)));
    await renderApp("/activity");
    await expect.element(text("Showing 2 of 2")).toBeInTheDocument();
    await expect
      .poll(() => lines())
      .toEqual([
        "Removed a dependency \u00b7 KEEL-1 Write the docs \u2192 KEEL-2 Second (deleted)",
        "Added a dependency \u00b7 KEEL-1 Write the docs \u2192 KEEL-2 Second (deleted)",
      ]);
    // The raw changes, which hold the IDs of the two items, are not shown.
    const shown = document.body.textContent ?? "";
    expect(shown).not.toContain("From:");
    expect(shown).not.toContain("finish_to_start");
    // A deleted item cannot be opened, so only the live end of each entry is a link.
    expect(
      [...document.querySelectorAll("[data-slot=history-entry] a")].map((anchor) => anchor.textContent),
    ).toEqual(["KEEL-1 Write the docs", "KEEL-1 Write the docs"]);
  });

  it("opens each of its two items by keyboard, and gets the focus back when the panel closes", async () => {
    const core = seed();
    core.state.items.push(second());
    core.state.activity.push(added(new Date(2026, 2, 11, 9, 0)));
    const { router } = await renderApp("/activity");
    const ends = [
      ["KEEL-1 Write the docs", "i1", "Write the docs"],
      ["KEEL-2 Second", "i2", "Second"],
    ] as const;
    await expect.element(link("KEEL-2 Second")).toBeInTheDocument();
    await page.getByRole("button", { name: "All", exact: true }).click();
    // Tab goes from the period filter to the predecessor and on to the successor.
    for (let steps = 0; steps < 5 && document.activeElement !== link(ends[0][0]).element(); steps += 1) {
      await userEvent.tab();
    }
    for (const [name, id, title] of ends) {
      if (id === "i2") await userEvent.tab();
      await expect.element(link(name)).toHaveFocus();
      await userEvent.keyboard("{Enter}");
      await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue(title);
      expect(router.state.location.pathname).toBe("/activity");
      expect(router.state.location.search).toMatchObject({ item: id });
      const panel = document.querySelector("[data-slot=drawer-popup]")!;
      await expect.poll(() => panel.contains(document.activeElement)).toBe(true);
      await userEvent.keyboard("{Escape}");
      await expect.element(page.getByRole("textbox", { name: "Title" })).not.toBeInTheDocument();
      await expect.element(link(name)).toHaveFocus();
    }
  });

  it("is told by its command alone when the entry that added it is not loaded", async () => {
    const core = seed();
    core.state.activity.push(removed(new Date(2026, 2, 11, 10, 0), "d9"));
    await renderApp("/activity");
    await expect.poll(() => lines()).toEqual(["Removed a dependency"]);
  });

  it("says an end is unknown when no item has its ID", async () => {
    const core = seed();
    core.state.activity.push(added(new Date(2026, 2, 11, 9, 0)));
    await renderApp("/activity");
    await expect
      .poll(() => lines())
      .toEqual(["Added a dependency \u00b7 KEEL-1 Write the docs \u2192 unknown item"]);
  });
});

describe("older entries", () => {
  it("appends the next page on 'Load older' and shows the total", async () => {
    const core = seed();
    const total = HISTORY_PAGE_SIZE + 5;
    for (let at = 0; at < total; at += 1) {
      core.state.activity.push(rename(`Title ${at}`, new Date(2026, 2, 11, 8, at)));
    }
    await renderApp("/activity");
    await expect.element(text(`Showing ${HISTORY_PAGE_SIZE} of up to ${total}`)).toBeInTheDocument();
    expect(document.querySelectorAll("[data-slot=history-entry]")).toHaveLength(HISTORY_PAGE_SIZE);
    await expect.element(text("Title: Title 0")).not.toBeInTheDocument();
    await loadOlder().click();
    await expect.element(text(`Showing ${total} of ${total}`)).toBeInTheDocument();
    expect(document.querySelectorAll("[data-slot=history-entry]")).toHaveLength(total);
    await expect.element(text("Title: Title 0")).toBeInTheDocument();
    await expect.element(loadOlder()).not.toBeInTheDocument();
    expect(activityQueries(core).map((asked) => asked.page)).toEqual([
      { limit: HISTORY_PAGE_SIZE, offset: 0 },
      { limit: HISTORY_PAGE_SIZE, offset: HISTORY_PAGE_SIZE },
    ]);
  });
});

describe("new entries", () => {
  it("refetches the feed on core-changed and shows the entry that was written", async () => {
    const core = seed();
    core.state.activity.push(rename("First", new Date(2026, 2, 11, 9, 0)));
    await renderApp("/activity");
    await expect.element(text("Title: First")).toBeInTheDocument();
    expect(activityQueries(core)).toHaveLength(1);

    core.state.activity.push(rename("Second", new Date(2026, 2, 11, 10, 0)));
    await core.emitChange([{ type: "item", id: "i1" }]);
    await expect.element(text("Title: Second")).toBeInTheDocument();
    await expect.element(text("Showing 2 of 2")).toBeInTheDocument();
    expect(activityQueries(core)).toHaveLength(2);
  });
});

describe("the states of the feed", () => {
  it("shows a loading state while the feed is read, then the entries", async () => {
    const core = seed();
    core.state.activity.push(rename("First", new Date(2026, 2, 11, 9, 0)));
    let release = () => {};
    core.state.gates.set("core_query:activity", new Promise<void>((resolve) => (release = resolve)));
    await renderApp("/activity");
    await expect.element(page.getByRole("status", { name: "Loading activity" })).toBeInTheDocument();
    release();
    await expect.element(text("Title: First")).toBeInTheDocument();
    await expect.element(page.getByRole("status", { name: "Loading activity" })).not.toBeInTheDocument();
  });

  it("says there is no activity yet when the workspace has none", async () => {
    seed();
    await renderApp("/activity");
    await expect.element(text("No activity yet")).toBeInTheDocument();
    expect(document.querySelector("[data-slot=empty-state] svg")).not.toBeNull();
  });

  it("says there is no activity in a chosen period that holds none, while older entries exist", async () => {
    const core = seed();
    core.state.activity.push(rename("Old", new Date(2020, 0, 1, 9, 0)));
    await renderApp("/activity");
    await expect.element(text("Title: Old")).toBeInTheDocument();
    await page.getByRole("button", { name: "Today", exact: true }).click();
    await expect.element(text("No activity in this period")).toBeInTheDocument();
    await expect.element(text("No activity yet")).not.toBeInTheDocument();
    await expect.element(text("Title: Old")).not.toBeInTheDocument();
    expect(document.querySelector("[data-slot=empty-state] svg")).not.toBeNull();
  });

  it("shows the error with a retry, never the empty state, and loads the feed on retry", async () => {
    const core = seed();
    core.state.activity.push(rename("First", new Date(2026, 2, 11, 9, 0)));
    core.state.failNext.set("core_query:activity", refuse({ kind: "storage", message: "The index is busy." }));
    await renderApp("/activity");
    await expect.element(text("The activity could not be loaded")).toBeInTheDocument();
    await expect.element(text("The index is busy.")).toBeInTheDocument();
    await expect.element(text("No activity yet")).not.toBeInTheDocument();
    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(text("Title: First")).toBeInTheDocument();
    await expect.element(text("The activity could not be loaded")).not.toBeInTheDocument();
  });

  it("shows the error, not the empty state, when a refresh fails over an empty feed", async () => {
    const core = seed();
    await renderApp("/activity");
    await expect.element(text("No activity yet")).toBeInTheDocument();
    core.state.failNext.set("core_query:activity", refuse({ kind: "storage", message: "The index is busy." }));
    await core.emitChange([{ type: "item", id: "i1" }]);
    await expect.element(text("The activity could not be refreshed")).toBeInTheDocument();
    await expect.element(text("No activity yet")).not.toBeInTheDocument();
  });
});
