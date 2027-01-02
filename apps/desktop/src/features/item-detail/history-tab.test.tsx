// The tab lays out under the app's stylesheet, as it does in the panel.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import {
  ADA,
  change,
  DOING,
  entry,
  fields,
  GONE,
  LEGACY,
  people,
  sized,
  TODO,
  workflows,
} from "@/features/history/test-fixtures";
import { formatLocalDate } from "@/features/history/format-time";
import { HISTORY_PAGE_SIZE } from "@/features/history/use-history-pages";
import { renderApp } from "@/features/shell/render-app";
import { SKELETON_DELAY_MS } from "@/features/shell/states";
import { installMatchMedia } from "@/test/match-media";
import { node } from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
import { installDetailCore } from "./detail-core";
import { HistoryTab } from "./history-tab";

type Core = ReturnType<typeof installDetailCore>;

/** A core with the task `t1` and the names the history refers to. */
function seed(): Core {
  const core = installDetailCore();
  core.state.items.push(node("t1", "task", "KEEL-1", "Write the docs"));
  core.state.workflows.push(...workflows());
  core.state.people.push(...people());
  core.state.fields.push(...fields());
  return core;
}

/** `count` renames of `t1`, newest first, numbered by their age. */
function renames(count: number) {
  return Array.from({ length: count }, (_, at) =>
    entry("update_item", [change("title", `Title ${count - at - 1}`, `Title ${count - at}`)]),
  );
}

const text = (value: string) => page.getByText(value, { exact: true });
const loadOlder = () => page.getByRole("button", { name: "Load older" });

beforeEach(() => {
  installMatchMedia(false);
});

afterEach(async () => {
  await cleanup();
  clearMocks();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("the history tab", () => {
  it("says each entry once, with its icon, in the panel the project route opens", async () => {
    const core = seed();
    core.state.projects.push(node("p1", "project", "KEEL", "Keel"));
    core.state.histories.set("t1", [
      entry("add_attachment", [sized("attachments", { added: 1, removed: 0 })]),
      entry("set_description", [sized("description", { added: 420, removed: 0 })]),
      entry("update_item", [change("priority", "urgent", "high")]),
      entry("create_item", [
        change("due_date", null, "2026-04-02"),
        change("id", null, "01a2c67f-0000-7000-8000-000000000000"),
        change("key", null, "KEEL-1"),
        change("kind", null, "task"),
      ]),
    ]);
    await renderApp("/projects/p1/list?item=t1");
    await page.getByRole("tab", { name: "History" }).click();
    await expect.element(text("Showing 4 of 4")).toBeInTheDocument();
    const said = [...document.querySelectorAll("[data-slot=history-entry]")].map((shown) =>
      [...shown.querySelectorAll(":scope > div > p, ul > li")].map((line) => line.textContent),
    );
    expect(said).toEqual([
      ["Added an attachment"],
      ["Edited the description (420 characters longer: 420 added, 0 removed)"],
      ["Priority: urgent → high"],
      ["Created the item", `Due date: ${formatLocalDate("2026-04-02")}`],
    ]);
    const icons = [...document.querySelectorAll("[data-slot=history-entry] > div:first-child > svg")].map(
      (icon) => icon.getAttribute("class")?.match(/lucide-([\w-]+)/)?.[1],
    );
    expect(icons).toEqual(["paperclip", "pencil", "pencil", "plus"]);
  });


  it("shows a loading state, then the entries newest first", async () => {
    const core = seed();
    core.state.histories.set("t1", [
      entry("set_status", [change("status_id", TODO, LEGACY)], { author: ADA }),
      entry("create_item", [change("title", null, "Write the docs")]),
    ]);
    let release = () => {};
    core.state.gates.set("history", new Promise<void>((resolve) => (release = resolve)));
    await renderWithCore(<HistoryTab itemId="t1" />);
    await expect.element(page.getByRole("status", { name: "Loading history" })).toBeInTheDocument();
    release();
    await expect.element(text("Status: To do → Legacy (deleted)")).toBeInTheDocument();
    await expect.element(text("Title: Write the docs")).toBeInTheDocument();
    expect(core.queriesOf("history")).toEqual([
      { type: "history", entity: { type: "node", id: "t1" }, page: { limit: HISTORY_PAGE_SIZE, offset: 0 } },
    ]);
    const kinds = [...document.querySelectorAll("[data-slot=history-entry] p")].map(
      (command) => command.textContent,
    );
    expect(kinds).toEqual(["Status: To do → Legacy (deleted)", "Created the item"]);
    await expect.element(text("Showing 2 of 2")).toBeInTheDocument();
    await expect.element(loadOlder()).not.toBeInTheDocument();
  });

  it("refreshes the relative times of its entries while it is open and stops when it closes", async () => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval", "Date"] });
    try {
      const core = seed();
      core.state.histories.set("t1", [entry("create_item", [change("title", null, "Write the docs")], { ts: Date.now() })]);
      await renderWithCore(<HistoryTab itemId="t1" />);
      await expect.element(text("just now")).toBeInTheDocument();
      await vi.advanceTimersByTimeAsync(5 * 60_000);
      await expect.element(text("5 min ago")).toBeInTheDocument();
      await cleanup();
      expect(vi.getTimerCount()).toBe(0);
    } finally {
      vi.useRealTimers();
    }
  });

  it("shows an empty state when the item has no history", async () => {
    seed();
    await renderWithCore(<HistoryTab itemId="t1" />);
    await expect.element(text("No history yet")).toBeInTheDocument();
    await expect.element(text("Changes to this item are listed here.")).toBeInTheDocument();
    expect(document.querySelector("[data-slot=empty-state] svg")).not.toBeNull();
  });

  it("shows the error with a retry, not the empty state, when a refresh fails over an empty history", async () => {
    const core = seed();
    await renderWithCore(<HistoryTab itemId="t1" />);
    await expect.element(text("No history yet")).toBeInTheDocument();
    core.state.failNextQuery.set("history", { kind: "storage", message: "The index is busy." });
    await core.emitChange([{ type: "item", id: "t1" }]);
    await expect.element(text("The history could not be refreshed")).toBeInTheDocument();
    await expect.element(text("The index is busy.")).toBeInTheDocument();
    await expect.element(text("No history yet")).not.toBeInTheDocument();

    core.state.histories.set("t1", [entry("create_item", [change("title", null, "Write the docs")])]);
    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(text("Title: Write the docs")).toBeInTheDocument();
    await expect.element(text("The history could not be refreshed")).not.toBeInTheDocument();
    expect(core.queriesOf("history")).toHaveLength(3);
  });

  it("draws the skeleton of the timeline only after the delay", async () => {
    const core = seed();
    core.state.histories.set("t1", [entry("create_item", [change("title", null, "Write the docs")])]);
    let release = () => {};
    core.state.gates.set("history", new Promise<void>((resolve) => (release = resolve)));
    const started = performance.now();
    await renderWithCore(<HistoryTab itemId="t1" />);
    if (performance.now() - started < SKELETON_DELAY_MS / 2) {
      expect(page.getByRole("status", { name: "Loading history" }).elements()).toHaveLength(0);
    }
    await expect.element(page.getByRole("status", { name: "Loading history" })).toBeInTheDocument();
    expect(document.querySelectorAll("[role=status] [data-slot=skeleton]").length).toBeGreaterThan(0);
    release();
    await expect.element(text("Title: Write the docs")).toBeInTheDocument();
  });

  it("lists the entries as a timeline with one hairline between them and none after the last", async () => {
    const core = seed();
    core.state.histories.set("t1", [
      entry("set_status", [change("status_id", TODO, DOING)]),
      entry("create_item", [change("title", null, "Write the docs")]),
    ]);
    await renderWithCore(<HistoryTab itemId="t1" />);
    await expect.element(text("Title: Write the docs")).toBeInTheDocument();
    const lines = [...document.querySelectorAll<HTMLElement>("[data-slot=history-line]")];
    expect(lines.map((line) => getComputedStyle(line).display !== "none")).toEqual([true, false]);
  });

  it("shows an error with a retry, never an empty history", async () => {
    const core = seed();
    core.state.histories.set("t1", [entry("create_item", [change("title", null, "Write the docs")])]);
    core.state.failNextQuery.set("history", { kind: "storage", message: "The index is busy." });
    await renderWithCore(<HistoryTab itemId="t1" />);
    await expect.element(text("The history could not be loaded")).toBeInTheDocument();
    await expect.element(text("The index is busy.")).toBeInTheDocument();
    await expect.element(text("No history yet")).not.toBeInTheDocument();
    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(text("Title: Write the docs")).toBeInTheDocument();
  });

  it("loads the next page on 'Load older', appends it and shows the total", async () => {
    const core = seed();
    core.state.histories.set("t1", renames(HISTORY_PAGE_SIZE + 5));
    await renderWithCore(<HistoryTab itemId="t1" />);
    await expect.element(text(`Showing ${HISTORY_PAGE_SIZE} of ${HISTORY_PAGE_SIZE + 5}`)).toBeInTheDocument();
    expect(document.querySelectorAll("[data-slot=history-entry]")).toHaveLength(HISTORY_PAGE_SIZE);
    await loadOlder().click();
    await expect
      .element(text(`Showing ${HISTORY_PAGE_SIZE + 5} of ${HISTORY_PAGE_SIZE + 5}`))
      .toBeInTheDocument();
    expect(document.querySelectorAll("[data-slot=history-entry]")).toHaveLength(HISTORY_PAGE_SIZE + 5);
    expect(core.queriesOf("history").map((query) => (query as { page: unknown }).page)).toEqual([
      { limit: HISTORY_PAGE_SIZE, offset: 0 },
      { limit: HISTORY_PAGE_SIZE, offset: HISTORY_PAGE_SIZE },
    ]);
    await expect.element(loadOlder()).not.toBeInTheDocument();
  });

  it("keeps the loaded entries and offers a retry when an older page fails", async () => {
    const core = seed();
    core.state.histories.set("t1", renames(HISTORY_PAGE_SIZE + 1));
    await renderWithCore(<HistoryTab itemId="t1" />);
    await expect.element(loadOlder()).toBeInTheDocument();
    core.state.failNextQuery.set("history", { kind: "storage", message: "The index is busy." });
    await loadOlder().click();
    await expect.element(text("Older history could not be loaded")).toBeInTheDocument();
    expect(document.querySelectorAll("[data-slot=history-entry]")).toHaveLength(HISTORY_PAGE_SIZE);
    await page.getByRole("button", { name: "Try again" }).click();
    await expect
      .element(text(`Showing ${HISTORY_PAGE_SIZE + 1} of ${HISTORY_PAGE_SIZE + 1}`))
      .toBeInTheDocument();
  });

  it("does not offer 'Load older' while the history is being refreshed", async () => {
    const core = seed();
    core.state.histories.set("t1", renames(HISTORY_PAGE_SIZE + 5));
    await renderWithCore(<HistoryTab itemId="t1" />);
    await expect.element(loadOlder()).toBeInTheDocument();

    let release = () => {};
    core.state.gates.set("history", new Promise<void>((resolve) => (release = resolve)));
    await core.emitChange([{ type: "item", id: "t1" }]);
    await expect.poll(() => core.queriesOf("history")).toHaveLength(2);
    await expect.element(loadOlder()).not.toBeInTheDocument();
    release();
    await expect.element(loadOlder()).toBeInTheDocument();
  });

  it("refreshes when the item changes", async () => {
    const core = seed();
    core.state.histories.set("t1", [entry("create_item", [change("title", null, "Write the docs")])]);
    await renderWithCore(<HistoryTab itemId="t1" />);
    await expect.element(text("Showing 1 of 1")).toBeInTheDocument();
    core.state.histories.set("t1", [
      entry("set_status", [change("status_id", TODO, DOING)]),
      ...core.state.histories.get("t1")!,
    ]);
    await core.emitChange([{ type: "item", id: "t1" }]);
    await expect.element(text("Status: To do → In progress")).toBeInTheDocument();
    await expect.element(text("Showing 2 of 2")).toBeInTheDocument();
  });

  it("shows deleted people and a placeholder while the names load", async () => {
    const core = seed();
    core.state.histories.set("t1", [
      entry("set_assignees", [change(`assignee_ids.${GONE}`, null, true)], { author: GONE }),
    ]);
    let release = () => {};
    core.state.gates.set("list_people", new Promise<void>((resolve) => (release = resolve)));
    await renderWithCore(<HistoryTab itemId="t1" />);
    await expect.element(text("Assigned …")).toBeInTheDocument();
    expect(document.body.textContent).not.toContain(GONE);
    release();
    await expect.element(text("Assigned Gone Person (deleted)")).toBeInTheDocument();
    await expect.element(text("Gone Person (deleted)")).toBeInTheDocument();
  });

  it("still shows the entries, with unknown names, when a name list fails, and retries it", async () => {
    const core = seed();
    core.state.histories.set("t1", [
      entry("set_assignees", [change(`assignee_ids.${ADA}`, null, true)]),
    ]);
    core.state.failNextQuery.set("list_people", { kind: "storage", message: "No people today." });
    await renderWithCore(<HistoryTab itemId="t1" />);
    await expect.element(text("Assigned unknown person")).toBeInTheDocument();
    await expect.element(text("Names could not be loaded")).toBeInTheDocument();
    await expect.element(text("No history yet")).not.toBeInTheDocument();
    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(text("Assigned Ada Lovelace")).toBeInTheDocument();
    await expect.element(text("Names could not be loaded")).not.toBeInTheDocument();
  });
});
