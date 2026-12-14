import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup, render } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import { CoreProvider } from "@/lib/core-provider";
import { createQueryClient } from "@/lib/query-client";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node, person, refuse, workflow } from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
import { ListView } from "./list-view";
import { DEFAULT_SORT } from "./list-search";
import { PAGE_SIZE } from "./use-item-pages";

type Shell = ReturnType<typeof installMockCore>;

const TODO = "s-todo";
const DOING = "s-doing";

/** A shell with the project `p1`, a workflow of two statuses, two people and `count` tasks. */
function seed(count = 0): Shell {
  const shell = installMockCore();
  shell.state.projects.push(node("p1", "project", "KEEL", "Keel"));
  shell.state.workflows.push(
    workflow("w1", [
      { id: TODO, name: "To do", category: "todo", color: "#6b7280" },
      { id: DOING, name: "In progress", category: "in_progress", color: "#3b82f6" },
    ]),
  );
  shell.state.people.push(person("u1", "Ada Lovelace"), person("u2", "Bob Gone", true));
  for (let index = 1; index <= count; index += 1) {
    const item = node(`i${index}`, "task", `KEEL-${index}`, `Task ${index}`);
    item.status = TODO;
    shell.state.items.push(item);
  }
  return shell;
}

function lastItemsQuery(shell: Shell) {
  const call = shell.callsOf("core_query:items").at(-1);
  return (call?.payload as { query: Record<string, unknown> }).query;
}

function scroller() {
  const element = document.querySelector<HTMLElement>("[data-testid=list-scroller]");
  if (!element) throw new Error("the list is not shown");
  return element;
}

function bodyRows() {
  return document.querySelectorAll("tbody tr");
}

beforeEach(() => {
  installMatchMedia(false);
  window.localStorage.clear();
});

afterEach(async () => {
  await cleanup();
  clearMocks();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  window.localStorage.clear();
});

describe("the list route", () => {
  it("is reached from the sidebar's project link and asks for the project's items", async () => {
    const shell = seed(1);
    await renderApp("/");
    await page.getByRole("link", { name: "KEEL Keel", exact: true }).click();
    await expect.element(page.getByRole("button", { name: "Task 1", exact: true })).toBeInTheDocument();
    expect(lastItemsQuery(shell)).toMatchObject({
      type: "items",
      filter: {
        type: "and",
        value: [
          { type: "predicate", value: { type: "project", projects: ["p1"] } },
          { type: "predicate", value: { type: "kind", kinds: ["epic", "task", "subtask"] } },
        ],
      },
      sort: [{ key: { type: "rank" }, direction: "ascending" }],
      page: { limit: PAGE_SIZE, offset: 0 },
    });
  });

  it("shows key, title, kind, status, priority, assignees and both dates of a row", async () => {
    const shell = seed();
    const item = node("i1", "epic", "KEEL-7", "Ship the list");
    item.status = DOING;
    item.priority = "urgent";
    item.assignees = ["u1"];
    item.start_date = "2026-03-04";
    item.due_date = "2026-04-30";
    shell.state.items.push(item);
    await renderApp("/projects/p1/list");

    const row = page.getByRole("row", { name: /KEEL-7/ });
    await expect.element(row).toBeInTheDocument();
    await expect.element(row.getByText("KEEL-7", { exact: true })).toBeInTheDocument();
    await expect.element(row.getByRole("button", { name: "Ship the list" })).toBeInTheDocument();
    await expect.element(row.getByText("Epic", { exact: true })).toBeInTheDocument();
    await expect.element(row.getByText("In progress", { exact: true })).toBeInTheDocument();
    await expect.element(row.getByText("Urgent", { exact: true })).toBeInTheDocument();
    await expect.element(row.getByText("Ada Lovelace", { exact: true })).toBeInTheDocument();
    await expect.element(row.getByText("Mar 4, 2026", { exact: true })).toBeInTheDocument();
    await expect.element(row.getByText("Apr 30, 2026", { exact: true })).toBeInTheDocument();
    const mark = row.getByRole("img", { name: "In progress", exact: true });
    await expect.element(mark).toBeInTheDocument();
    expect(getComputedStyle(mark.element()).color).toBe("rgb(59, 130, 246)");
  });

  it("shows the status the core says the row is shown with, not the stored one", async () => {
    const shell = seed();
    const item = node("i1", "task", "KEEL-1", "Fallback");
    item.status = "deleted-status";
    shell.state.items.push(item);
    shell.state.shownStatus.set("i1", DOING);
    await renderApp("/projects/p1/list");
    await expect.element(page.getByRole("button", { name: "Fallback" })).toBeInTheDocument();
    await expect.element(page.getByText("In progress", { exact: true })).toBeInTheDocument();
  });

  it("says so for a row without a status", async () => {
    const shell = seed();
    shell.state.items.push(node("i1", "task", "KEEL-1", "Statusless"));
    await renderApp("/projects/p1/list");
    await expect.element(page.getByText("No status", { exact: true })).toBeInTheDocument();
  });

  it("shows a deleted person as assignee as a deleted person", async () => {
    const shell = seed();
    const item = node("i1", "task", "KEEL-1", "Handover");
    item.status = TODO;
    item.assignees = ["u2"];
    shell.state.items.push(item);
    await renderApp("/projects/p1/list");
    await expect.element(page.getByText("deleted person", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText("Bob Gone", { exact: true })).not.toBeInTheDocument();
  });

  it("sends the sort of a header click and keeps it in the URL", async () => {
    const shell = seed(2);
    const { router } = await renderApp("/projects/p1/list");
    await expect.element(page.getByRole("button", { name: "Task 1" })).toBeInTheDocument();

    await page.getByRole("button", { name: "Title", exact: true }).click();
    await expect
      .poll(() => lastItemsQuery(shell).sort)
      .toEqual([{ key: { type: "title" }, direction: "ascending" }]);
    expect(router.state.location.search).toMatchObject({ sort: "title", dir: "ascending" });

    await page.getByRole("button", { name: "Title", exact: true }).click();
    await expect
      .poll(() => lastItemsQuery(shell).sort)
      .toEqual([{ key: { type: "title" }, direction: "descending" }]);
    expect(router.state.location.search).toMatchObject({ sort: "title", dir: "descending" });

    await page.getByRole("button", { name: "Due", exact: true }).click();
    await expect
      .poll(() => lastItemsQuery(shell).sort)
      .toEqual([{ key: { type: "due_date" }, direction: "ascending" }]);
  });

  it("reads the sort back from the URL", async () => {
    const shell = seed(2);
    await renderApp("/projects/p1/list?sort=priority&dir=descending");
    await expect.element(page.getByRole("button", { name: "Task 1" })).toBeInTheDocument();
    expect(lastItemsQuery(shell).sort).toEqual([
      { key: { type: "priority" }, direction: "descending" },
    ]);
    expect(document.querySelector("th[aria-sort=descending]")?.textContent).toBe("Priority");
  });

  it("falls back to the default order for a sort in the URL it does not know", async () => {
    const shell = seed(1);
    await renderApp("/projects/p1/list?sort=nonsense&dir=sideways");
    await expect.element(page.getByRole("button", { name: "Task 1" })).toBeInTheDocument();
    expect(lastItemsQuery(shell).sort).toEqual([
      { key: { type: DEFAULT_SORT.column }, direction: DEFAULT_SORT.direction },
    ]);
  });

  it("sets the item search parameter when a row is clicked", async () => {
    seed(2);
    const { router } = await renderApp("/projects/p1/list?sort=title");
    await page.getByRole("row", { name: /Task 2/ }).click();
    await expect.poll(() => router.state.location.search).toMatchObject({ item: "i2", sort: "title" });
  });

  it("opens the item of a focused title with the keyboard", async () => {
    seed(2);
    const { router } = await renderApp("/projects/p1/list");
    const title = page.getByRole("button", { name: "Task 1" });
    await expect.element(title).toBeInTheDocument();
    (title.element() as HTMLElement).focus();
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => router.state.location.search).toMatchObject({ item: "i1" });
  });
});

describe("paging", () => {
  it("asks for the next page at the end of the first and appends it", async () => {
    const shell = seed(250);
    await renderApp("/projects/p1/list");
    await expect.element(page.getByText("100 of 250", { exact: true })).toBeInTheDocument();
    expect(bodyRows()).toHaveLength(100);
    expect(shell.callsOf("core_query:items")).toHaveLength(1);

    scroller().scrollTop = scroller().scrollHeight;
    await expect.element(page.getByText("200 of 250", { exact: true })).toBeInTheDocument();
    expect(lastItemsQuery(shell).page).toEqual({ limit: PAGE_SIZE, offset: 100 });
    expect(bodyRows()).toHaveLength(200);

    scroller().scrollTop = scroller().scrollHeight;
    await expect.element(page.getByText("250 of 250", { exact: true })).toBeInTheDocument();
    expect(bodyRows()).toHaveLength(250);
    expect(new Set([...bodyRows()].map((row) => row.textContent)).size).toBe(250);
    // Everything is loaded: the end of the list asks for nothing more.
    const calls = shell.callsOf("core_query:items").length;
    scroller().scrollTop = scroller().scrollHeight;
    await new Promise((resolve) => setTimeout(resolve, 200));
    expect(shell.callsOf("core_query:items")).toHaveLength(calls);
  });

  it("refreshes the loaded pages before it asks for the next one", async () => {
    const shell = seed(250);
    await renderApp("/projects/p1/list");
    await expect.element(page.getByText("100 of 250", { exact: true })).toBeInTheDocument();
    expect(shell.callsOf("core_query:items")).toHaveLength(1);

    // A change refreshes the loaded page, and the refresh is under way when the end of the list
    // comes into view.
    let release = () => {};
    shell.state.gates.set(
      "core_query:items",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await shell.emitChange([{ type: "item", id: "i1" }]);
    await expect.poll(() => shell.callsOf("core_query:items")).toHaveLength(2);
    scroller().scrollTop = scroller().scrollHeight;
    await new Promise((resolve) => setTimeout(resolve, 300));
    expect(shell.callsOf("core_query:items")).toHaveLength(2);

    release();
    await expect.element(page.getByText("200 of 250", { exact: true })).toBeInTheDocument();
    const offsets = shell
      .callsOf("core_query:items")
      .map((call) => (call.payload as { query: { page: { offset: number } } }).query.page.offset);
    expect(offsets).toEqual([0, 0, 100]);
  });

  it("lists a row once that a change moved onto two pages", async () => {
    const shell = seed(150);
    await renderApp("/projects/p1/list");
    await expect.element(page.getByText("100 of 150", { exact: true })).toBeInTheDocument();

    // An item is added in front while the first page is shown: the 100th row is also the first of
    // the next page.
    const added = node("new", "task", "KEEL-151", "Added in front");
    added.status = TODO;
    shell.state.items.unshift(added);
    scroller().scrollTop = scroller().scrollHeight;
    await expect.element(page.getByText("150 of 151", { exact: true })).toBeInTheDocument();
    expect(bodyRows()).toHaveLength(150);
  });

  it("offers a retry when the next page cannot be loaded, and keeps the rows", async () => {
    const shell = seed(250);
    await renderApp("/projects/p1/list");
    await expect.element(page.getByText("100 of 250", { exact: true })).toBeInTheDocument();

    shell.state.failNext.set(
      "core_query:items",
      refuse({ kind: "storage", message: "the disk is gone" }),
    );
    scroller().scrollTop = scroller().scrollHeight;
    await expect.element(page.getByText("The next items could not be loaded", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText("the disk is gone", { exact: true })).toBeInTheDocument();
    expect(bodyRows()).toHaveLength(100);

    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(page.getByText("200 of 250", { exact: true })).toBeInTheDocument();
    await expect
      .element(page.getByText("The next items could not be loaded", { exact: true }))
      .not.toBeInTheDocument();
  });

  it("restores the scroll position of the last visit", async () => {
    seed(250);
    window.localStorage.setItem("keel.list-scroll.p1", "1500");
    await renderApp("/projects/p1/list");
    await expect.element(page.getByText("100 of 250", { exact: true })).toBeInTheDocument();
    await expect.poll(() => scroller().scrollTop).toBeGreaterThan(1400);
  });

  it("restores the saved position of the project it switches to when its rows are already loaded", async () => {
    seed(250);
    const view = (projectId: string) => (
      <CoreProvider client={client}>
        <ListView
          onOpenItem={() => {}}
          onSortsChange={() => {}}
          projectId={projectId}
          sorts={[]}
        />
      </CoreProvider>
    );
    const client = createQueryClient();
    const { rerender } = await render(view("p1"));
    await expect.element(page.getByText("100 of 250", { exact: true })).toBeInTheDocument();
    scroller().scrollTop = 800;
    await expect.poll(() => window.localStorage.getItem("keel.list-scroll.p1")).toBe("800");

    // The other project is loaded, then the first is shown again from the cache: the rows, their
    // count and whether there is a next page are what they were, and only the project differs.
    await rerender(view("p2"));
    await expect.element(page.getByText("100 of 250", { exact: true })).toBeInTheDocument();
    expect(scroller().scrollTop).toBe(0);
    await rerender(view("p1"));
    await expect.poll(() => scroller().scrollTop).toBeGreaterThan(700);
  });

  it("keeps the scroll position on this device", async () => {
    seed(250);
    await renderApp("/projects/p1/list");
    await expect.element(page.getByText("100 of 250", { exact: true })).toBeInTheDocument();
    scroller().scrollTop = 800;
    await expect.poll(() => window.localStorage.getItem("keel.list-scroll.p1")).toBe("800");
  });
});

describe("loading, empty and error states", () => {
  it("shows skeleton rows while the items load", async () => {
    const shell = seed(1);
    let release = () => {};
    shell.state.gates.set(
      "core_query:items",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderApp("/projects/p1/list");
    await expect.element(page.getByRole("status", { name: "Loading items", exact: true })).toBeInTheDocument();
    expect(document.querySelectorAll("[data-slot=skeleton]").length).toBeGreaterThan(0);
    release();
    await expect.element(page.getByRole("button", { name: "Task 1" })).toBeInTheDocument();
    await expect
      .element(page.getByRole("status", { name: "Loading items", exact: true }))
      .not.toBeInTheDocument();
  });

  it("shows an empty state for a project without items", async () => {
    seed();
    await renderApp("/projects/p1/list");
    await expect.element(page.getByText("No items yet", { exact: true })).toBeInTheDocument();
  });

  it("shows the error with a retry, never an empty list", async () => {
    const shell = seed(1);
    shell.state.failNext.set(
      "core_query:items",
      refuse({ kind: "storage", message: "the index is unreadable" }),
    );
    await renderApp("/projects/p1/list");
    await expect.element(page.getByText("The items could not be loaded", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText("the index is unreadable", { exact: true })).toBeInTheDocument();
    expect(page.getByText("No items yet").elements()).toHaveLength(0);

    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(page.getByRole("button", { name: "Task 1" })).toBeInTheDocument();
  });

  it("shows the error when the statuses and people cannot be read", async () => {
    const shell = seed(1);
    shell.state.failNext.set(
      "core_query:list_people",
      refuse({ kind: "storage", message: "people are unreadable" }),
    );
    await renderApp("/projects/p1/list");
    await expect
      .element(page.getByText("The statuses and people could not be loaded", { exact: true }))
      .toBeInTheDocument();
    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(page.getByRole("button", { name: "Task 1" })).toBeInTheDocument();
  });
});

describe("a long list", () => {
  it("renders 1,000 loaded rows and stays scrollable", async () => {
    seed(1000);
    await renderWithCore(
      <ListView
        onOpenItem={() => {}}
        onSortsChange={() => {}}
        pageSize={1000}
        projectId="p1"
        sorts={[]}
      />,
    );
    await expect.element(page.getByText("1,000 of 1,000", { exact: true })).toBeInTheDocument();
    expect(bodyRows()).toHaveLength(1000);
    expect(scroller().scrollHeight).toBeGreaterThan(scroller().clientHeight);
    scroller().scrollTop = scroller().scrollHeight;
    expect(scroller().scrollTop).toBeGreaterThan(0);
  });
});
