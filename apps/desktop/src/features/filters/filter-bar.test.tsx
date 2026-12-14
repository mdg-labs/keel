import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node, person, refuse, workflow } from "@/test/mock-core";
import "@/styles/globals.css";
import type { Condition } from "./ast";
import { toFilterParam } from "./url";

type Shell = ReturnType<typeof installMockCore>;
type Wire = { type: string; value?: unknown } & Record<string, unknown>;
type ItemsQuery = { filter: Wire; sort: unknown[]; page: { limit: number; offset: number } };

const TODO = "s-todo";
const DOING = "s-doing";
const DONE = "s-done";

/** A shell with the project `p1`, a workflow of three statuses, two people and three tasks. */
function seed(): Shell {
  const shell = installMockCore();
  const project = node("p1", "project", "KEEL", "Keel");
  project.workflow = "w1";
  shell.state.projects.push(project);
  shell.state.workflows.push(
    workflow("w1", [
      { id: TODO, name: "To do", category: "todo", color: "#6b7280" },
      { id: DOING, name: "In progress", category: "in_progress", color: "#3b82f6" },
      { id: DONE, name: "Done", category: "done", color: "#22c55e" },
    ]),
  );
  shell.state.people.push(person("u1", "Ada Lovelace"), person("u2", "Bob Gone", true));
  for (const [id, title, status] of [
    ["i1", "Write docs", TODO],
    ["i2", "Fix login", DOING],
    ["i3", "Ship it", DOING],
  ] as const) {
    const item = node(id, "task", `KEEL-${id}`, title);
    item.status = status;
    shell.state.items.push(item);
  }
  return shell;
}

function queries(shell: Shell): ItemsQuery[] {
  return shell
    .callsOf("core_query:items")
    .map((call) => (call.payload as { query: ItemsQuery }).query);
}

const last = (shell: Shell) => queries(shell).at(-1) as ItemsQuery;

/** The parts of an `and` filter. */
const parts = (query: ItemsQuery) => query.filter.value as Wire[];

const predicate = (value: object): Wire => ({ type: "predicate", value });
const statusIs = (...statuses: string[]) => predicate({ type: "status", statuses });

const BASE = [
  predicate({ type: "project", projects: ["p1"] }),
  predicate({ type: "kind", kinds: ["epic", "task", "subtask"] }),
];

function filterUrl(path: string, conditions: Condition[], more = "") {
  return `${path}?filter=${encodeURIComponent(JSON.stringify(toFilterParam(conditions)))}${more}`;
}

const popup = () => page.getByRole("dialog");

async function addFilter(field: string) {
  await page.getByRole("button", { name: "Add filter" }).click();
  await popup().getByRole("button", { name: field, exact: true }).click();
}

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

describe("the filter bar on the list and the board", () => {
  it("narrows the list query and every board column query, and restores them when cleared", async () => {
    const shell = seed();
    const { router } = await renderApp("/projects/p1/list");
    await expect.element(page.getByRole("button", { name: "Write docs" })).toBeInTheDocument();
    expect(parts(last(shell))).toEqual(BASE);

    await addFilter("Status");
    await popup().getByRole("checkbox", { name: "In progress" }).click();
    await popup().getByRole("button", { name: "Apply" }).click();
    await expect.element(page.getByRole("button", { name: "Status is In progress" })).toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Write docs" })).not.toBeInTheDocument();
    expect(parts(last(shell))).toEqual([...BASE, statusIs(DOING)]);
    expect(router.state.location.search.filter).toEqual({
      v: 1,
      all: [{ field: "status", is: [DOING] }],
    });

    // The board keeps the conditions: each column asks for its own status and the condition.
    await page.getByRole("link", { name: "Board", exact: true }).click();
    await expect.element(page.getByRole("region", { name: "In progress" })).toBeInTheDocument();
    await expect
      .poll(() => {
        const columns = queries(shell).filter(
          (query) => parts(query).length === 4 && query.page.limit === 50,
        );
        return [TODO, DOING, DONE].map((status) =>
          columns.some(
            (query) =>
              JSON.stringify(parts(query)) ===
              JSON.stringify([...BASE, statusIs(status), statusIs(DOING)]),
          ),
        );
      })
      .toEqual([true, true, true]);

    await page.getByRole("button", { name: "Clear filters" }).click();
    await expect
      .poll(() => {
        const columns = queries(shell).filter(
          (query) => parts(query).length === 3 && query.page.limit === 50,
        );
        return [TODO, DOING, DONE].map((status) =>
          columns.some(
            (query) => JSON.stringify(parts(query)) === JSON.stringify([...BASE, statusIs(status)]),
          ),
        );
      })
      .toEqual([true, true, true]);
    expect(router.state.location.search.filter).toBeUndefined();
  });

  it("sends the bar's conditions to the board as a count of what matches, once", async () => {
    const shell = seed();
    await renderApp(filterUrl("/projects/p1/board", [{ field: "status", is: [DOING] }]));
    await expect.element(page.getByRole("region", { name: "In progress" })).toBeInTheDocument();
    const counts = queries(shell).filter((query) => query.page.limit === 1);
    expect(counts.map((query) => parts(query))).toEqual([[...BASE, statusIs(DOING)]]);
  });

  it("offers the Overdue preset and sends a due date before today with a category that is not done", async () => {
    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime(new Date(2026, 11, 13, 12, 0, 0));
    const shell = seed();
    await renderApp("/projects/p1/list");
    await expect.element(page.getByRole("button", { name: "Write docs" })).toBeInTheDocument();

    await addFilter("Due date");
    await popup().getByRole("radio", { name: "Overdue (before today, not done)" }).click();
    await popup().getByRole("button", { name: "Apply" }).click();
    await expect
      .element(page.getByRole("button", { name: "Due date is overdue" }))
      .toBeInTheDocument();
    expect(parts(last(shell))).toEqual([
      ...BASE,
      {
        type: "and",
        value: [
          predicate({ type: "due_date", date: { type: "before", date: "2026-12-13" } }),
          { type: "not", value: predicate({ type: "status_category", categories: ["done"] }) },
        ],
      },
    ]);
  });

  it("sends a typed date, a title text, a person with unassigned and a negation as the core reads them", async () => {
    const shell = seed();
    await renderApp("/projects/p1/list");
    await expect.element(page.getByRole("button", { name: "Write docs" })).toBeInTheDocument();

    await addFilter("Start date");
    await popup().getByRole("radio", { name: "After a date" }).click();
    await popup().getByLabelText("Date", { exact: true }).fill("2026-05-01");
    await popup().getByRole("button", { name: "Apply" }).click();
    expect(parts(last(shell)).at(-1)).toEqual(
      predicate({ type: "start_date", date: { type: "after", date: "2026-05-01" } }),
    );

    await addFilter("Title");
    await popup().getByLabelText("Title contains").fill("login");
    await popup().getByRole("checkbox", { name: "Negate this condition" }).click();
    await popup().getByRole("button", { name: "Apply" }).click();
    expect(parts(last(shell)).at(-1)).toEqual({
      type: "not",
      value: predicate({ type: "title", op: "contains", value: "login" }),
    });
    await expect
      .element(page.getByRole("button", { name: "Title does not contain “login”" }))
      .toBeInTheDocument();

    await addFilter("Assignee");
    await expect
      .element(popup().getByRole("checkbox", { name: "Bob Gone" }))
      .not.toBeInTheDocument();
    await popup().getByRole("checkbox", { name: "Ada Lovelace" }).click();
    await popup().getByRole("checkbox", { name: "Unassigned" }).click();
    await popup().getByRole("button", { name: "Apply" }).click();
    expect(parts(last(shell)).at(-1)).toEqual({
      type: "or",
      value: [predicate({ type: "assignee", people: ["u1"] }), predicate({ type: "unassigned" })],
    });
  });

  it("cannot apply a condition that names nothing", async () => {
    seed();
    await renderApp("/projects/p1/list");
    await addFilter("Priority");
    await expect.element(popup().getByRole("button", { name: "Apply" })).toBeDisabled();
    await popup().getByRole("checkbox", { name: "No priority" }).click();
    await expect.element(popup().getByRole("button", { name: "Apply" })).toBeEnabled();
  });

  it("edits a condition in place and removes one", async () => {
    const shell = seed();
    await renderApp(
      filterUrl("/projects/p1/list", [
        { field: "status", is: [TODO] },
        { field: "kind", is: ["epic"] },
      ]),
    );
    await page.getByRole("button", { name: "Status is To do" }).click();
    await popup().getByRole("checkbox", { name: "To do" }).click();
    await popup().getByRole("checkbox", { name: "Done" }).click();
    await popup().getByRole("button", { name: "Apply" }).click();
    await expect.element(page.getByRole("button", { name: "Status is Done" })).toBeInTheDocument();
    expect(parts(last(shell))).toEqual([
      ...BASE,
      statusIs(DONE),
      predicate({ type: "kind", kinds: ["epic"] }),
    ]);

    await page.getByRole("button", { name: "Remove filter: Kind is Epic" }).click();
    await expect
      .element(page.getByRole("button", { name: "Kind is Epic" }))
      .not.toBeInTheDocument();
    expect(parts(last(shell))).toEqual([...BASE, statusIs(DONE)]);
  });

  it("shows a condition on a status or a person that is gone as such, and it can be removed", async () => {
    const shell = seed();
    await renderApp(
      filterUrl("/projects/p1/list", [
        { field: "status", is: ["deleted-id"] },
        { field: "assignee", is: ["u2"] },
      ]),
    );
    await expect
      .element(page.getByRole("button", { name: "Status is deleted status" }))
      .toBeInTheDocument();
    await expect
      .element(page.getByRole("button", { name: "Assignee is deleted person" }))
      .toBeInTheDocument();
    await page.getByRole("button", { name: "Remove filter: Status is deleted status" }).click();
    await page.getByRole("button", { name: "Remove filter: Assignee is deleted person" }).click();
    await expect.element(page.getByRole("button", { name: "Clear filters" })).not.toBeInTheDocument();
    expect(parts(last(shell))).toEqual(BASE);
  });

  it("survives a URL it cannot read: the conditions it understands stay, the rest is dropped", async () => {
    const shell = seed();
    const raw = JSON.stringify({
      v: 1,
      all: [{ field: "wat" }, { field: "kind", is: ["task"] }, { field: "due", date: { op: "before", date: "soon" } }],
    });
    await renderApp(
      `/projects/p1/list?filter=${encodeURIComponent(raw)}&group=sideways&sort=nonsense`,
    );
    await expect.element(page.getByRole("button", { name: "Kind is Task" })).toBeInTheDocument();
    expect(parts(last(shell))).toEqual([...BASE, predicate({ type: "kind", kinds: ["task"] })]);

  });

  it("shows the board for a URL that carries a filter it cannot read, and a sort and a grouping", async () => {
    seed();
    await renderApp("/projects/p1/board?filter=%7Bnot%20json&group=status&sort=title");
    await expect.element(page.getByRole("region", { name: "In progress" })).toBeInTheDocument();
  });

  it("keeps the sort and the grouping of the list in the URL when the board is shown and back", async () => {
    seed();
    const { router } = await renderApp("/projects/p1/list?sort=title&dir=descending&group=status");
    await expect.element(page.getByRole("link", { name: "Board", exact: true })).toBeInTheDocument();
    await page.getByRole("link", { name: "Board", exact: true }).click();
    await expect.element(page.getByRole("region", { name: "In progress" })).toBeInTheDocument();
    expect(router.state.location.search).toMatchObject({
      sort: "title",
      dir: "descending",
      group: "status",
    });
    await page.getByRole("link", { name: "List", exact: true }).click();
    await expect.element(page.getByRole("heading", { name: "In progress" })).toBeInTheDocument();
  });

  it("stops offering conditions when the query they make would pass the core's limits", async () => {
    seed();
    const many: Condition[] = Array.from({ length: 400 }, (_, index) => ({
      field: "title",
      contains: `t${index}`,
    }));
    await renderApp(filterUrl("/projects/p1/list", many));
    await expect
      .element(page.getByText("No more conditions fit: the query would be larger than the core accepts."))
      .toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Add filter" })).toBeDisabled();
  });
});

describe("the sort menu", () => {
  it("sends the chosen keys in order and keeps them in the URL", async () => {
    const shell = seed();
    const { router } = await renderApp("/projects/p1/list");
    await expect.element(page.getByRole("button", { name: "Write docs" })).toBeInTheDocument();

    await page.getByRole("button", { name: "Sort", exact: true }).click();
    await popup().getByRole("button", { name: "Priority", exact: true }).click();
    await popup().getByRole("button", { name: "Title", exact: true }).click();
    await popup().getByRole("button", { name: "Priority: ascending, change direction" }).click();
    await expect
      .poll(() => last(shell).sort)
      .toEqual([
        { key: { type: "priority" }, direction: "descending" },
        { key: { type: "title" }, direction: "ascending" },
      ]);
    expect(router.state.location.search).toMatchObject({
      sort: "priority,title",
      dir: "descending,ascending",
    });

    await popup().getByRole("button", { name: "Move Title first" }).click();
    await expect
      .poll(() => last(shell).sort)
      .toEqual([
        { key: { type: "title" }, direction: "ascending" },
        { key: { type: "priority" }, direction: "descending" },
      ]);
    await popup().getByRole("button", { name: "Remove Title" }).click();
    await expect
      .poll(() => last(shell).sort)
      .toEqual([{ key: { type: "priority" }, direction: "descending" }]);
  });

  it("is the same state as the column headers: a header click sets the keys the menu shows", async () => {
    const shell = seed();
    const { router } = await renderApp("/projects/p1/list?sort=due_date,title&dir=ascending,descending");
    await expect.element(page.getByRole("button", { name: "Write docs" })).toBeInTheDocument();
    expect(last(shell).sort).toEqual([
      { key: { type: "due_date" }, direction: "ascending" },
      { key: { type: "title" }, direction: "descending" },
    ]);
    await page.getByRole("button", { name: "Title", exact: true }).click();
    await expect
      .poll(() => last(shell).sort)
      .toEqual([{ key: { type: "title" }, direction: "ascending" }]);
    expect(router.state.location.search).toMatchObject({ sort: "title", dir: "ascending" });
    await page.getByRole("button", { name: "Sort (1)" }).click();
    await expect.element(popup().getByText("1. Title")).toBeInTheDocument();
    await expect.element(popup().getByText("2. Due date")).not.toBeInTheDocument();
  });

  it("refuses more keys than the core accepts", async () => {
    const shell = seed();
    const all =
      "rank,title,status,priority,start_date,due_date,created_at,updated_at,rank,title";
    await renderApp(`/projects/p1/list?sort=${all}`);
    await expect.element(page.getByRole("button", { name: "Write docs" })).toBeInTheDocument();
    expect(last(shell).sort).toHaveLength(8);
    await page.getByRole("button", { name: "Sort (8)" }).click();
    await expect.element(popup().getByText("A sort has at most 8 keys.")).toBeInTheDocument();
    await expect.element(popup().getByText("Add a sort key")).not.toBeInTheDocument();
  });
});

describe("the states of a filtered list and board", () => {
  const status = (...is: string[]): Condition[] => [{ field: "status", is }];

  it("says no items match, with a way to clear the filters, and not that the project is empty", async () => {
    seed();
    const { router } = await renderApp(filterUrl("/projects/p1/list", status(DONE)));
    await expect.element(page.getByText("No items match", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText("No items yet")).not.toBeInTheDocument();
    await page.getByRole("button", { name: "Clear filters" }).first().click();
    await expect.element(page.getByRole("button", { name: "Write docs" })).toBeInTheDocument();
    await expect.element(page.getByText("No items match", { exact: true })).not.toBeInTheDocument();
    expect(router.state.location.search.filter).toBeUndefined();
  });

  it("keeps the project's own empty state when no filter is active", async () => {
    const shell = seed();
    shell.state.items.length = 0;
    await renderApp("/projects/p1/list");
    await expect.element(page.getByText("No items yet", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText("No items match", { exact: true })).not.toBeInTheDocument();
  });

  it("says no items match on the board too, and clears the filters", async () => {
    seed();
    await renderApp(filterUrl("/projects/p1/board", status(DONE), "&sort=title"));
    await expect.element(page.getByText("No items match", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByRole("region", { name: "Done" })).toBeInTheDocument();
    await page.getByRole("button", { name: "Clear filters" }).first().click();
    await expect.element(page.getByText("No items match", { exact: true })).not.toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Fix login" })).toBeInTheDocument();
  });

  it("shows the core's refusal of the list's query, not an empty list", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_query:items",
      refuse({ kind: "validation", message: "invalid: the filter has more than 256 parts" }),
    );
    await renderApp(filterUrl("/projects/p1/list", status(DOING)));
    await expect
      .element(page.getByText("invalid: the filter has more than 256 parts"))
      .toBeInTheDocument();
    await expect.element(page.getByText("The items could not be loaded")).toBeInTheDocument();
    await expect.element(page.getByText("No items match")).not.toBeInTheDocument();
    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(page.getByRole("button", { name: "Fix login" })).toBeInTheDocument();
  });

  it("shows the core's refusal of the board's query once", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_query:items",
      refuse({ kind: "validation", message: "invalid: the filter nests deeper than 16 levels" }),
    );
    await renderApp(filterUrl("/projects/p1/board", status(DOING)));
    await expect
      .element(page.getByText("invalid: the filter nests deeper than 16 levels"))
      .toBeInTheDocument();
    await expect.element(page.getByText("The board could not be loaded")).toBeInTheDocument();
    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(page.getByRole("region", { name: "In progress" })).toBeInTheDocument();
  });

  it("shows the loading state of a filtered list", async () => {
    const shell = seed();
    let release: () => void = () => {};
    shell.state.gates.set(
      "core_query:items",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderApp(filterUrl("/projects/p1/list", status(DOING)));
    await expect
      .element(page.getByRole("status", { name: "Loading items", exact: true }))
      .toBeInTheDocument();
    release();
    await expect.element(page.getByRole("button", { name: "Fix login" })).toBeInTheDocument();
  });

  it("shows the loading state of a filtered board", async () => {
    const shell = seed();
    let release: () => void = () => {};
    shell.state.gates.set(
      "core_query:items",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderApp(filterUrl("/projects/p1/board", status(DOING)));
    await expect.element(page.getByRole("status", { name: "Loading board" })).toBeInTheDocument();
    release();
    await expect.element(page.getByRole("region", { name: "In progress" })).toBeInTheDocument();
  });
});

describe("a quick add under a filter", () => {
  async function quickAdd(title: string) {
    const input = page.getByRole("textbox", { name: "New task title" });
    await input.fill(title);
    await page.getByRole("button", { name: "Add task" }).click();
  }

  it("says so when the new item does not match the filter, and clears the filters on request", async () => {
    const shell = seed();
    const { router } = await renderApp(
      filterUrl("/projects/p1/list", [{ field: "status", is: [DOING] }]),
    );
    await expect.element(page.getByRole("button", { name: "Fix login" })).toBeInTheDocument();
    await quickAdd("Brand new");
    await expect
      .element(page.getByText("The item you added does not match the active filters, so it is not shown."))
      .toBeInTheDocument();
    // The check asks the core with the conditions and the title.
    expect(parts(last(shell))).toEqual([
      ...BASE,
      predicate({ type: "title", op: "equals", value: "Brand new" }),
      statusIs(DOING),
    ]);

    await page.getByRole("alert").getByRole("button", { name: "Clear filters" }).click();
    await expect.element(page.getByRole("button", { name: "Brand new" })).toBeInTheDocument();
    await expect
      .element(page.getByText("The item you added does not match the active filters"))
      .not.toBeInTheDocument();
    expect(router.state.location.search.filter).toBeUndefined();
  });

  it("says nothing when the new item is shown", async () => {
    seed();
    await renderApp(filterUrl("/projects/p1/list", [{ field: "priority", is: ["urgent"] }]));
    await expect.element(page.getByRole("button", { name: "Fix login" })).toBeInTheDocument();
    await quickAdd("Visible one");
    await expect.element(page.getByRole("button", { name: "Visible one" })).toBeInTheDocument();
    await expect
      .element(page.getByText("The item you added does not match the active filters"))
      .not.toBeInTheDocument();
  });

  it("says so on the board when the new item does not match", async () => {
    seed();
    await renderApp(filterUrl("/projects/p1/board", [{ field: "status", is: [TODO] }]));
    await expect.element(page.getByRole("region", { name: "To do" })).toBeInTheDocument();
    await page.getByRole("button", { name: "Add task to In progress" }).click();
    await page.getByRole("textbox", { name: "New task title in In progress" }).fill("Elsewhere");
    await userEvent.keyboard("{Enter}");
    await expect
      .element(page.getByText("The item you added does not match the active filters, so it is not shown."))
      .toBeInTheDocument();
  });
});
