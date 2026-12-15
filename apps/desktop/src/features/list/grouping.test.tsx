import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import type { GroupBy } from "@/features/filters/url";
import type { FieldDef_Serialize } from "@/lib/bindings.gen";
import { WORKSPACE_INFO_KEY } from "@/lib/use-core";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node, PERSON, person, workflow, workspaceInfo } from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
import "@/styles/globals.css";
import { ListView } from "./list-view";

type Shell = ReturnType<typeof installMockCore>;
type Wire = { type: string; value?: unknown } & Record<string, unknown>;
type ItemsQuery = { filter: Wire; sort: unknown[]; page: { limit: number; offset: number } };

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

const TODO = "s-todo";
const DOING = "s-doing";

/** A shell with the project `p1` (a workflow of two statuses), two people and `todo` tasks in To do. */
function seed(todo: number): Shell {
  const shell = installMockCore();
  const project = node("p1", "project", "KEEL", "Keel");
  project.workflow = "w1";
  shell.state.projects.push(project);
  shell.state.workflows.push(
    workflow("w1", [
      { id: TODO, name: "To do", category: "todo", color: "#6b7280" },
      { id: DOING, name: "In progress", category: "in_progress", color: "#3b82f6" },
    ]),
  );
  shell.state.people.push(person("u1", "Ada Lovelace"), person("u2", "Bob Gone", true));
  for (let index = 1; index <= todo; index += 1) {
    const item = node(`t${index}`, "task", `KEEL-${index}`, `Todo ${index}`);
    item.status = TODO;
    shell.state.items.push(item);
  }
  const doing = node("d1", "task", "KEEL-90", "Doing one");
  doing.status = DOING;
  shell.state.items.push(doing);
  return shell;
}

function queries(shell: Shell): ItemsQuery[] {
  return shell
    .callsOf("core_query:items")
    .map((call) => (call.payload as { query: ItemsQuery }).query);
}

const predicate = (value: object): Wire => ({ type: "predicate", value });

/** The extra predicate of each query that asks for a group: the third part of its `and`. */
function groupPredicates(shell: Shell): unknown[] {
  return queries(shell)
    .filter((query) => query.page.limit !== 1)
    .map((query) => (query.filter.value as Wire[])[2]);
}

async function renderList(group: GroupBy, pageSize = 2) {
  await renderWithCore(
    <ListView
      group={group}
      onOpenItem={vi.fn()}
      onSortsChange={vi.fn()}
      pageSize={pageSize}
      projectId="p1"
      sorts={[]}
    />,
  );
}

const rowsOf = (title: string) => page.getByRole("button", { name: title, exact: true });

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

describe("a list grouped by status", () => {
  it("has a section per status in workflow order, each with the count the core reports", async () => {
    seed(5);
    await renderList("status");
    await expect.element(page.getByRole("heading", { name: "To do" })).toBeInTheDocument();
    await expect.element(page.getByRole("heading", { name: "In progress" })).toBeInTheDocument();
    const headings = [...document.querySelectorAll("[data-testid=list-group] h3")].map(
      (heading) => heading.textContent,
    );
    expect(headings).toEqual(["To do", "In progress"]);
    // The count is the group's total, not the rows loaded: two of five are loaded.
    await expect.element(page.getByLabelText("5 items")).toBeInTheDocument();
    await expect.element(page.getByLabelText("1 items")).toBeInTheDocument();
    expect(document.querySelectorAll("[role=row][class*=cursor-pointer]")).toHaveLength(3);
  });

  it("asks one query per status with the group's status before the bar's conditions", async () => {
    const shell = seed(1);
    await renderList("status");
    await expect.element(rowsOf("Todo 1")).toBeInTheDocument();
    expect(groupPredicates(shell)).toEqual(
      expect.arrayContaining([
        predicate({ type: "status", statuses: [TODO] }),
        predicate({ type: "status", statuses: [DOING] }),
      ]),
    );
  });

  it("pages inside a group without showing a row twice", async () => {
    seed(5);
    await renderList("status");
    await expect.element(rowsOf("Todo 2")).toBeInTheDocument();
    const loaded = () =>
      [...document.querySelectorAll("[role=row][class*=cursor-pointer]")].map((row) => row.textContent);
    expect(loaded().filter((text) => text?.includes("Todo "))).toHaveLength(2);

    await page.getByRole("button", { name: /Load more in To do \(2 of 5\)/ }).click();
    await expect.element(rowsOf("Todo 4")).toBeInTheDocument();
    await page.getByRole("button", { name: /Load more in To do \(4 of 5\)/ }).click();
    await expect.element(rowsOf("Todo 5")).toBeInTheDocument();

    const titles = [1, 2, 3, 4, 5].map((index) => `KEEL-${index}`);
    const text = loaded().join("\n");
    for (const key of titles) expect(text.split(key).length - 1).toBe(1);
    await expect
      .element(page.getByRole("button", { name: /Load more in To do/ }))
      .not.toBeInTheDocument();
    // The other group is untouched, and its header still counts one.
    await expect.element(rowsOf("Doing one")).toBeInTheDocument();
  });

  it("moves a row to its new group after an inline edit, and leaves it in only one", async () => {
    seed(1);
    await renderList("status");
    await expect.element(rowsOf("Todo 1")).toBeInTheDocument();
    const section = (name: string) => page.getByRole("rowgroup", { name, exact: true });
    await expect.element(section("To do").getByRole("row", { name: /KEEL-1/ })).toBeInTheDocument();

    await page.getByRole("combobox", { name: "Status: To do" }).click();
    await page.getByRole("option", { name: "In progress", exact: true }).click();
    await expect
      .element(section("In progress").getByRole("row", { name: /KEEL-1/ }))
      .toBeInTheDocument();
    await expect.element(page.getByRole("rowgroup", { name: "To do", exact: true })).not.toBeInTheDocument();
    const copies = [...document.querySelectorAll("[role=row]")].filter((row) =>
      row.textContent?.includes("Todo 1"),
    );
    expect(copies).toHaveLength(1);
  });

  it("does not add a next page to the pages from before a change while the group refreshes", async () => {
    const shell = seed(5);
    await renderList("status");
    await expect.element(rowsOf("Todo 2")).toBeInTheDocument();
    const loadMore = page.getByRole("button", { name: /Load more in To do/ });
    await expect.element(loadMore).toBeEnabled();

    // The refresh that follows the edit is held open.
    let release: () => void = () => {};
    shell.state.gates.set(
      "core_query:items",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await page
      .getByRole("row", { name: /KEEL-1/ })
      .getByRole("combobox", { name: "Status: To do" })
      .click();
    await page.getByRole("option", { name: "In progress", exact: true }).click();
    await expect.poll(() => shell.callsOf("core_execute:set_status")).toHaveLength(1);
    await expect.element(loadMore).toBeDisabled();

    release();
    await expect
      .element(page.getByRole("rowgroup", { name: "In progress", exact: true }).getByRole("row", { name: /KEEL-1/ }))
      .toBeInTheDocument();
    await expect.element(loadMore).toBeEnabled();
    await loadMore.click();
    await expect.element(rowsOf("Todo 4")).toBeInTheDocument();
    const copies = [...document.querySelectorAll("[role=row]")].filter((row) =>
      row.textContent?.includes("Todo 1"),
    );
    expect(copies).toHaveLength(1);
    await expect
      .element(page.getByRole("rowgroup", { name: "To do", exact: true }).getByRole("row", { name: /KEEL-1/ }))
      .not.toBeInTheDocument();
  });

  it("hides a group with no items, and keeps the project's empty state when there are none at all", async () => {
    const shell = seed(0);
    shell.state.items.length = 0;
    await renderList("status");
    await expect.element(page.getByText("No items yet", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByRole("heading", { name: "To do" })).not.toBeInTheDocument();
  });
});

describe("a list grouped by something else", () => {
  it("asks for each person, deleted ones included, and for the unassigned", async () => {
    const shell = seed(1);
    await renderList("assignee");
    await expect.element(page.getByText("An item with several assignees is listed under each of them.")).toBeInTheDocument();
    await expect.element(page.getByRole("heading", { name: "Unassigned" }).first()).toBeInTheDocument();
    expect(groupPredicates(shell)).toEqual(
      expect.arrayContaining([
        predicate({ type: "assignee", people: ["u1"] }),
        predicate({ type: "assignee", people: ["u2"] }),
        predicate({ type: "unassigned" }),
      ]),
    );
  });

  it("asks for each priority and for none", async () => {
    const shell = seed(1);
    await renderList("priority");
    await expect.element(rowsOf("Todo 1").first()).toBeInTheDocument();
    expect(groupPredicates(shell)).toEqual(
      expect.arrayContaining([
        predicate({ type: "priority", priorities: ["urgent"] }),
        predicate({ type: "priority", priorities: ["low"] }),
        predicate({ type: "no_priority" }),
      ]),
    );
  });

  it("asks for each kind", async () => {
    const shell = seed(1);
    await renderList("kind");
    await expect.element(rowsOf("Todo 1").first()).toBeInTheDocument();
    expect(groupPredicates(shell)).toEqual(
      expect.arrayContaining([
        predicate({ type: "kind", kinds: ["epic"] }),
        predicate({ type: "kind", kinds: ["task"] }),
        predicate({ type: "kind", kinds: ["subtask"] }),
      ]),
    );
  });

  it("groups by parent under the parents' titles, with the top level as no parent", async () => {
    const shell = seed(1);
    shell.state.items.push(node("e1", "epic", "KEEL-50", "Big epic"));
    await renderList("parent");
    await expect.element(page.getByRole("heading", { name: "No parent" })).toBeInTheDocument();
    await expect.element(page.getByRole("heading", { name: "KEEL-50 Big epic" })).toBeInTheDocument();
    expect(groupPredicates(shell)).toEqual(
      expect.arrayContaining([
        predicate({ type: "parent", parent: "p1" }),
        predicate({ type: "parent", parent: "e1" }),
      ]),
    );
  });
});

describe("the add row of a group", () => {
  const addRow = (group: string) => page.getByRole("textbox", { name: `New task title in ${group}` });
  const addButton = (group: string) => page.getByRole("button", { name: `Add item to ${group}` });

  it("is offered by a status group, and not by the one for items without a status", async () => {
    const shell = seed(1);
    shell.state.items.push(node("n1", "task", "KEEL-91", "Bare"));
    await renderList("status");
    await expect.element(rowsOf("Bare").first()).toBeInTheDocument();
    await expect.element(page.getByRole("heading", { name: "No status" })).toBeInTheDocument();
    await expect.element(addRow("To do")).toBeInTheDocument();
    await expect.element(addButton("To do")).toBeInTheDocument();
    await expect.element(addRow("In progress")).toBeInTheDocument();
    await expect.element(addRow("No status")).not.toBeInTheDocument();
    await expect.element(addButton("No status")).not.toBeInTheDocument();
  });

  it("is offered by the unassigned and a person's group, and not by a deleted person's", async () => {
    seed(1);
    await renderList("assignee");
    await expect.element(page.getByRole("heading", { name: "Unassigned" })).toBeInTheDocument();
    for (const group of ["Unassigned", "Ada Lovelace"]) {
      await expect.element(addRow(group)).toBeInTheDocument();
      await expect.element(addButton(group)).toBeInTheDocument();
    }
    await expect.element(page.getByRole("heading", { name: "deleted person (Bob Gone)" })).toBeInTheDocument();
    await expect.element(addRow("deleted person (Bob Gone)")).not.toBeInTheDocument();
    await expect.element(addButton("deleted person (Bob Gone)")).not.toBeInTheDocument();
  });

  it("is offered by a priority group and by the one for no priority", async () => {
    seed(1);
    await renderList("priority");
    await expect.element(page.getByRole("heading", { name: "No priority" })).toBeInTheDocument();
    for (const group of ["No priority", "Urgent"]) {
      await expect.element(addRow(group)).toBeInTheDocument();
      await expect.element(addButton(group)).toBeInTheDocument();
    }
  });

  it("is offered by the kind groups that can sit under the project, and not by the subtask group", async () => {
    seed(1);
    await renderList("kind");
    await expect.element(page.getByRole("heading", { name: "Subtask" })).toBeInTheDocument();
    await expect.element(addRow("Task")).toBeInTheDocument();
    await expect.element(addButton("Task")).toBeInTheDocument();
    await expect.element(addRow("Subtask")).not.toBeInTheDocument();
    await expect.element(addButton("Subtask")).not.toBeInTheDocument();
  });

  it("is offered by the groups of a parent, the one for no parent included", async () => {
    const shell = seed(1);
    shell.state.items.push(node("e1", "epic", "KEEL-50", "Big epic"));
    await renderList("parent");
    await expect.element(page.getByRole("heading", { name: "KEEL-50 Big epic" })).toBeInTheDocument();
    await expect.element(addRow("No parent")).toBeInTheDocument();
    await expect.element(addButton("KEEL-50 Big epic")).toBeInTheDocument();
  });
});

describe("the add row of a group in a project with required fields", () => {
  const created = (shell: Shell) =>
    shell
      .callsOf("core_execute:create_item")
      .map((call) => (call.payload as { command: unknown }).command);

  it("opens the New item dialog in the status of the group", async () => {
    const shell = seed(1);
    shell.state.fields.push(REQUIRED_FIELD);
    await renderList("status", 10);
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

  it("opens it on the kind and the parent of a parent group", async () => {
    const shell = seed(1);
    shell.state.fields.push(REQUIRED_FIELD);
    shell.state.items.push(node("e1", "epic", "KEEL-50", "Big epic"));
    await renderList("parent", 10);
    await page.getByRole("textbox", { name: "New task title in KEEL-50 Big epic" }).fill("Under it");
    await userEvent.keyboard("{Enter}");

    await expect
      .element(page.getByRole("textbox", { name: "Title", exact: true }))
      .toHaveValue("Under it");
    await page.getByRole("textbox", { name: "Notes", exact: true }).fill("Because");
    await page.getByRole("button", { name: "Create item" }).click();
    await expect.poll(() => created(shell)).toEqual([
      {
        type: "create_item",
        kind: "task",
        parent: "e1",
        title: "Under it",
        status: TODO,
        fields: { f1: "Because" },
      },
    ]);
  });

  it("opens it on the priority of a priority group", async () => {
    const shell = seed(1);
    shell.state.fields.push(REQUIRED_FIELD);
    await renderList("priority", 10);
    await page.getByRole("textbox", { name: "New task title in High" }).fill("Needs notes");
    await userEvent.keyboard("{Enter}");

    await expect
      .element(page.getByRole("textbox", { name: "Title", exact: true }))
      .toHaveValue("Needs notes");
    await expect.element(page.getByRole("combobox", { name: "Priority: High" })).toBeInTheDocument();
    await page.getByRole("textbox", { name: "Notes", exact: true }).fill("Because");
    await page.getByRole("button", { name: "Create item" }).click();
    await expect.poll(() => created(shell)).toEqual([
      {
        type: "create_item",
        kind: "task",
        parent: "p1",
        title: "Needs notes",
        status: TODO,
        priority: "high",
        fields: { f1: "Because" },
      },
    ]);
  });

  it("opens it with the person of a person's group as the assignee", async () => {
    const shell = seed(1);
    shell.state.fields.push(REQUIRED_FIELD);
    await renderList("assignee", 10);
    await page.getByRole("textbox", { name: "New task title in Ada Lovelace" }).fill("Needs notes");
    await userEvent.keyboard("{Enter}");

    await expect
      .element(page.getByRole("textbox", { name: "Title", exact: true }))
      .toHaveValue("Needs notes");
    await expect
      .element(page.getByRole("combobox", { name: "Assignees: Ada Lovelace" }))
      .toBeInTheDocument();
    await page.getByRole("textbox", { name: "Notes", exact: true }).fill("Because");
    await page.getByRole("button", { name: "Create item" }).click();
    await expect.poll(() => created(shell)).toEqual([
      {
        type: "create_item",
        kind: "task",
        parent: "p1",
        title: "Needs notes",
        status: TODO,
        assignees: ["u1"],
        fields: { f1: "Because" },
      },
    ]);
  });
});

describe("a grouped list in a read-only workspace", () => {
  it("disables the add button of each group and sends nothing", async () => {
    const shell = seed(2);
    const { client } = await renderWithCore(
      <ListView group="status" onOpenItem={vi.fn()} onSortsChange={vi.fn()} projectId="p1" sorts={[]} />,
    );
    await expect.element(rowsOf("Todo 1")).toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Add item to To do", exact: true })).toBeEnabled();
    client.setQueryData(WORKSPACE_INFO_KEY, workspaceInfo(true));
    await expect.element(page.getByRole("button", { name: "Add item to To do", exact: true })).toBeDisabled();
    await expect
      .element(page.getByRole("button", { name: "Add item to In progress", exact: true }))
      .toBeDisabled();
    expect(shell.callsOf("core_execute")).toEqual([]);
  });
});
