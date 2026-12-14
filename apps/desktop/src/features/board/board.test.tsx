import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import type { FieldDef_Serialize } from "@/lib/bindings.gen";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node, PERSON, person, refuse, workflow } from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
import "@/styles/globals.css";
import { Board } from "./board";
import { PAGE_SIZE } from "./use-board-columns";

type Shell = ReturnType<typeof installMockCore>;

const TODO = "s-todo";
const DOING = "s-doing";
const DONE = "s-done";
const audit = { created_at: 0, created_by: PERSON, updated_at: 0, updated_by: PERSON };

const REQUIRED_FIELD: FieldDef_Serialize = {
  id: "f1",
  name: "Notes",
  field_type: "text",
  options: [],
  required: true,
  audit,
  tombstone: null,
};

/** A shell with the project `p1`, a workflow of three statuses and one person; `withWorkflow` off leaves the project without one. */
function seed(options: { withWorkflow?: boolean } = {}): Shell {
  const shell = installMockCore();
  const project = node("p1", "project", "KEEL", "Keel");
  if (options.withWorkflow !== false) project.workflow = "w1";
  shell.state.projects.push(project);
  shell.state.workflows.push(
    workflow("w1", [
      { id: TODO, name: "To do", category: "todo", color: "#6b7280" },
      { id: DOING, name: "In progress", category: "in_progress", color: "#3b82f6" },
      { id: DONE, name: "Done", category: "done", color: "#22c55e" },
    ]),
  );
  shell.state.people.push(person("u1", "Ada Lovelace"));
  return shell;
}

function task(shell: Shell, id: string, title: string, status: string | null) {
  const item = node(id, "task", `KEEL-${id}`, title);
  item.status = status;
  shell.state.items.push(item);
  return item;
}

function column(name: string) {
  return page.getByRole("region", { name, exact: true });
}

function created(shell: Shell): unknown[] {
  return shell
    .callsOf("core_execute:create_item")
    .map((call) => (call.payload as { command: unknown }).command);
}

async function renderBoard(options: { pageSize?: number; onOpenItem?: (id: string) => void } = {}) {
  await renderWithCore(
    <Board
      onOpenItem={options.onOpenItem ?? vi.fn()}
      pageSize={options.pageSize}
      projectId="p1"
    />,
  );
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

describe("the board", () => {
  it("draws a column per status in workflow order, with the count of each", async () => {
    const shell = seed();
    task(shell, "1", "First", TODO);
    task(shell, "2", "Second", TODO);
    task(shell, "3", "Third", DOING);
    await renderBoard();

    await expect.element(column("To do").getByText("2", { exact: true })).toBeInTheDocument();
    await expect.element(column("In progress").getByText("1", { exact: true })).toBeInTheDocument();
    await expect.element(column("Done").getByText("0", { exact: true })).toBeInTheDocument();
    const names = [...document.querySelectorAll("section[aria-label] h2")].map((heading) =>
      heading.textContent?.trim(),
    );
    expect(names).toEqual(["To do", "In progress", "Done"]);
  });

  it("asks each column for its status in rank order, a page at a time", async () => {
    const shell = seed();
    task(shell, "1", "First", TODO);
    await renderBoard();
    await expect.element(page.getByRole("button", { name: "First", exact: true })).toBeInTheDocument();

    const queries = shell
      .callsOf("core_query:items")
      .map((call) => (call.payload as { query: Record<string, unknown> }).query);
    expect(queries).toHaveLength(3);
    for (const [index, status] of [TODO, DOING, DONE].entries()) {
      expect(queries[index]).toEqual({
        type: "items",
        filter: {
          type: "and",
          value: [
            { type: "predicate", value: { type: "project", projects: ["p1"] } },
            { type: "predicate", value: { type: "kind", kinds: ["epic", "task", "subtask"] } },
            { type: "predicate", value: { type: "status", statuses: [status] } },
          ],
        },
        sort: [{ key: { type: "rank" }, direction: "ascending" }],
        page: { limit: PAGE_SIZE, offset: 0 },
      });
    }
  });

  it("lists the cards of a column in the order the core answers, which is rank order", async () => {
    const shell = seed();
    task(shell, "1", "Alpha", TODO);
    task(shell, "2", "Bravo", TODO);
    task(shell, "3", "Charlie", TODO);
    await renderBoard();
    await expect.element(page.getByRole("button", { name: "Charlie", exact: true })).toBeInTheDocument();
    const titles = [
      ...(document.querySelector("[data-testid=column-cards]")?.querySelectorAll("button") ?? []),
    ].map((button) => button.textContent);
    expect(titles).toEqual(["Alpha", "Bravo", "Charlie"]);
  });

  it("shows key, title, priority, assignees and due date on a card", async () => {
    const shell = seed();
    const item = task(shell, "7", "Ship the board", DOING);
    item.priority = "urgent";
    item.assignees = ["u1"];
    item.due_date = "2026-04-30";
    await renderBoard();

    const card = column("In progress");
    await expect.element(card.getByText("KEEL-7", { exact: true })).toBeInTheDocument();
    await expect.element(card.getByRole("button", { name: "Ship the board" })).toBeInTheDocument();
    await expect.element(card.getByText("Urgent", { exact: true })).toBeInTheDocument();
    await expect.element(card.getByText("Ada Lovelace", { exact: true })).toBeInTheDocument();
    await expect.element(card.getByText("Apr 30, 2026", { exact: true })).toBeInTheDocument();
  });

  it("appends the next page with Load more, and the count stays the total", async () => {
    const shell = seed();
    for (let index = 1; index <= 5; index += 1) task(shell, String(index), `Task ${index}`, TODO);
    await renderBoard({ pageSize: 2 });

    await expect.element(column("To do").getByText("5", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Task 2", exact: true })).toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Task 3", exact: true })).not.toBeInTheDocument();

    await column("To do").getByRole("button", { name: "Load more" }).click();
    await expect.element(page.getByRole("button", { name: "Task 4", exact: true })).toBeInTheDocument();
    await column("To do").getByRole("button", { name: "Load more" }).click();
    await expect.element(page.getByRole("button", { name: "Task 5", exact: true })).toBeInTheDocument();
    await expect
      .element(column("To do").getByRole("button", { name: "Load more" }))
      .not.toBeInTheDocument();
    const offsets = shell
      .callsOf("core_query:items")
      .map((call) => (call.payload as { query: { page: { offset: number } } }).query.page)
      .map((paged) => paged.offset)
      .filter((offset) => offset > 0);
    expect(offsets).toEqual([2, 4]);
  });

  it("does not add a next page to the pages from before a change while the column refreshes", async () => {
    const shell = seed();
    for (let index = 1; index <= 5; index += 1) task(shell, String(index), `Task ${index}`, TODO);
    await renderBoard({ pageSize: 2 });
    await expect.element(page.getByRole("button", { name: "Task 2", exact: true })).toBeInTheDocument();
    const loadMore = column("To do").getByRole("button", { name: "Load more" });
    await expect.element(loadMore).toBeEnabled();

    // The refresh that follows the change is held open.
    let release: () => void = () => {};
    shell.state.gates.set(
      "core_query:items",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    const before = shell.callsOf("core_query:items").length;
    const moved = shell.state.items.find((item) => item.id === "1");
    if (moved) moved.status = DOING;
    await shell.emitChange([{ type: "item", id: "1" }]);
    await expect.poll(() => shell.callsOf("core_query:items").length).toBeGreaterThan(before);
    await expect.element(loadMore).toBeDisabled();

    release();
    await expect
      .element(column("In progress").getByRole("button", { name: "Task 1", exact: true }))
      .toBeInTheDocument();
    await expect.element(loadMore).toBeEnabled();
    await loadMore.click();
    await expect.element(page.getByRole("button", { name: "Task 4", exact: true })).toBeInTheDocument();
    expect(
      [...document.querySelectorAll("[data-testid=column-cards] button")].filter(
        (button) => button.textContent === "Task 1",
      ),
    ).toHaveLength(1);
    await expect
      .element(column("To do").getByRole("button", { name: "Task 1", exact: true }))
      .not.toBeInTheDocument();
  });

  it("shows an item whose stored status was deleted in the column of the status the core gives it", async () => {
    const shell = seed();
    task(shell, "1", "Orphan", "deleted-status");
    shell.state.shownStatus.set("1", DOING);
    await renderBoard();
    await expect
      .element(column("In progress").getByRole("button", { name: "Orphan", exact: true }))
      .toBeInTheDocument();
    await expect
      .element(column("To do").getByRole("button", { name: "Orphan", exact: true }))
      .not.toBeInTheDocument();
  });

  it("opens the item of a clicked card", async () => {
    const shell = seed();
    task(shell, "1", "Open me", TODO);
    const onOpenItem = vi.fn();
    await renderBoard({ onOpenItem });
    await page.getByRole("button", { name: "Open me", exact: true }).click();
    expect(onOpenItem).toHaveBeenCalledWith("1");
  });
});

describe("the states of the board", () => {
  it("shows skeleton cards in a column until its items arrive", async () => {
    const shell = seed();
    task(shell, "1", "Late", TODO);
    let release = () => {};
    shell.state.gates.set(
      "core_query:items",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderBoard();
    await expect.element(column("To do")).toBeInTheDocument();
    await expect
      .element(page.getByRole("status", { name: "Loading items in To do" }))
      .toBeInTheDocument();
    expect(document.querySelectorAll("[data-slot=skeleton]").length).toBeGreaterThan(0);

    release();
    await expect.element(page.getByRole("button", { name: "Late", exact: true })).toBeInTheDocument();
    await expect
      .element(page.getByRole("status", { name: "Loading items in To do" }))
      .not.toBeInTheDocument();
  });

  it("says so in a column without items, and still offers the quick add", async () => {
    seed();
    await renderBoard();
    await expect.element(column("Done").getByText("No items", { exact: true })).toBeInTheDocument();
    await expect
      .element(column("Done").getByRole("button", { name: "Add task to Done" }))
      .toBeInTheDocument();
  });

  it("shows why the board could not be loaded and loads it on a retry", async () => {
    const shell = seed();
    task(shell, "1", "Back again", TODO);
    shell.state.failNext.set(
      "core_query:list_workflows",
      refuse({ kind: "storage", message: "the disk is gone" }),
    );
    await renderBoard();
    await expect.element(page.getByText("The board could not be loaded", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText("the disk is gone", { exact: true })).toBeInTheDocument();

    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(page.getByRole("button", { name: "Back again", exact: true })).toBeInTheDocument();
    await expect
      .element(page.getByText("The board could not be loaded", { exact: true }))
      .not.toBeInTheDocument();
  });

  it("shows the error of one column in that column, with a retry", async () => {
    const shell = seed();
    task(shell, "1", "Fine", TODO);
    task(shell, "2", "Broken", DOING);
    shell.state.failNext.set(
      "core_query:items",
      refuse({ kind: "storage", message: "the disk is gone" }),
    );
    await renderBoard();
    // Failed queries are retried once by the client before they show; the first column asked fails.
    await expect
      .element(page.getByText("The items in To do could not be loaded", { exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Broken", exact: true })).toBeInTheDocument();

    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(page.getByRole("button", { name: "Fine", exact: true })).toBeInTheDocument();
  });

  it("explains a project without a workflow instead of drawing columns", async () => {
    const shell = seed({ withWorkflow: false });
    await renderBoard();
    await expect.element(page.getByText("No workflow", { exact: true })).toBeInTheDocument();
    await expect
      .element(page.getByText("This project has no workflow, so there are no columns to show."))
      .toBeInTheDocument();
    expect(document.querySelector("[data-testid=board]")).toBeNull();
    expect(shell.callsOf("core_query:items")).toEqual([]);
  });
});

describe("the quick add of a column", () => {
  it("creates a task in the status of the column and shows it there", async () => {
    const shell = seed();
    task(shell, "1", "Existing", DOING);
    await renderBoard();
    await column("In progress").getByRole("button", { name: "Add task to In progress" }).click();
    const input = page.getByRole("textbox", { name: "New task title in In progress" });
    await input.fill("Fresh task");
    await userEvent.keyboard("{Enter}");

    await expect.poll(() => created(shell)).toEqual([
      { type: "create_item", kind: "task", parent: "p1", title: "Fresh task", status: DOING },
    ]);
    await expect
      .element(column("In progress").getByRole("button", { name: "Fresh task", exact: true }))
      .toBeInTheDocument();
    await expect.element(input).toHaveValue("");
    await expect.element(input).toHaveFocus();
  });

  it("sends nothing for a blank title, and Escape closes the input", async () => {
    const shell = seed();
    await renderBoard();
    await column("To do").getByRole("button", { name: "Add task to To do" }).click();
    const input = page.getByRole("textbox", { name: "New task title in To do" });
    await input.fill("   ");
    await userEvent.keyboard("{Enter}");
    expect(shell.callsOf("core_execute")).toEqual([]);

    await userEvent.keyboard("{Escape}");
    await expect.element(input).not.toBeInTheDocument();
    await expect
      .element(column("To do").getByRole("button", { name: "Add task to To do" }))
      .toBeInTheDocument();
  });

  it("keeps the title and shows the message when the create failed", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:create_item",
      refuse({ kind: "storage", message: "The workspace could not be written." }),
    );
    await renderBoard();
    await column("To do").getByRole("button", { name: "Add task to To do" }).click();
    const input = page.getByRole("textbox", { name: "New task title in To do" });
    await input.fill("Keep this");
    await userEvent.keyboard("{Enter}");
    await expect.element(page.getByRole("alert")).toHaveTextContent("The workspace could not be written.");
    await expect.element(input).toHaveValue("Keep this");
    expect(shell.state.items).toHaveLength(0);
  });

  it("opens the New item dialog in the status of the column for a project with required fields", async () => {
    const shell = seed();
    shell.state.fields.push(REQUIRED_FIELD);
    await renderBoard();
    await column("In progress").getByRole("button", { name: "Add task to In progress" }).click();
    await page.getByRole("textbox", { name: "New task title in In progress" }).fill("Needs notes");
    await userEvent.keyboard("{Enter}");

    await expect
      .element(page.getByRole("textbox", { name: "Title", exact: true }))
      .toHaveValue("Needs notes");
    expect(created(shell)).toEqual([]);
    await page.getByRole("textbox", { name: "Notes", exact: true }).fill("Because");
    await page.getByRole("button", { name: "Create item" }).click();
    await expect.poll(() => created(shell)).toEqual([
      {
        type: "create_item",
        kind: "task",
        parent: "p1",
        title: "Needs notes",
        status: DOING,
        fields: { f1: "Because" },
      },
    ]);
  });
});

describe("the board route", () => {
  it("is reached from the project's Board link, and the List link goes back", async () => {
    const shell = seed();
    task(shell, "1", "On the board", TODO);
    const { router } = await renderApp("/projects/p1/list");
    await expect
      .element(page.getByRole("link", { name: "List", exact: true }))
      .toHaveAttribute("aria-current", "page");

    await page.getByRole("link", { name: "Board", exact: true }).click();
    await expect.element(column("To do")).toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/projects/p1/board");
    await expect
      .element(page.getByRole("link", { name: "Board", exact: true }))
      .toHaveAttribute("aria-current", "page");

    await page.getByRole("link", { name: "List", exact: true }).click();
    await expect.element(page.getByRole("table")).toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/projects/p1/list");
    expect(shell.callsOf("core_query:items").length).toBeGreaterThan(0);
  });

  it("puts the item of a clicked card in the URL, which opens the detail panel", async () => {
    const shell = seed();
    task(shell, "1", "Open me", TODO);
    const { router } = await renderApp("/projects/p1/board");
    await page.getByRole("button", { name: "Open me", exact: true }).click();
    expect(router.state.location.search).toMatchObject({ item: "1" });
    expect(router.state.location.pathname).toBe("/projects/p1/board");
  });
});
