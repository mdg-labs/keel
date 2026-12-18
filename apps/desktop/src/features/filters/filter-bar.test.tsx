import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { answersDrawn } from "@/test/answers-drawn";
import { expectNeverShown } from "@/test/toast-absence";
import { field, installMockCore, node, person, refuse, workflow } from "@/test/mock-core";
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

/** The toolbar's Filter control: named "Filter", with the number of conditions after it. */
const filterControl = () => page.getByRole("button", { name: /^Filter( \d+)?$/ });

async function addFilter(field: string) {
  await filterControl().click();
  await page.getByRole("menuitem", { name: field, exact: true }).click();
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
  it("refuses an edit that would make the query larger than the core accepts, and applies one that fits", async () => {
    const shell = seed();
    // 247 title conditions are the most that fit next to the project, the kinds and what the costliest view adds.
    const many: Condition[] = Array.from({ length: 247 }, (_, index) => ({
      field: "title",
      contains: `t${index}`,
    }));
    await renderApp(filterUrl("/projects/p1/list", many));
    const chip = page.getByRole("button", { name: "Title contains “t0”", exact: true });
    await expect.element(chip).toBeInTheDocument();
    const asked = queries(shell).length;

    await chip.click();
    await popup().getByRole("checkbox", { name: "Negate this condition" }).click();
    await popup().getByRole("button", { name: "Apply" }).click();
    await expect
      .element(popup().getByText("This change does not fit: the query would be larger than the core accepts."))
      .toBeInTheDocument();
    await expect.element(popup().getByLabelText("Title contains")).toBeInTheDocument();
    await expect.element(chip).toBeInTheDocument();
    expect(page.getByRole("list", { name: "Active filters" }).getByRole("listitem").elements()).toHaveLength(247);
    expect(queries(shell)).toHaveLength(asked);

    await popup().getByRole("checkbox", { name: "Negate this condition" }).click();
    await popup().getByLabelText("Title contains").fill("changed");
    await popup().getByRole("button", { name: "Apply" }).click();
    await expect
      .element(page.getByRole("button", { name: "Title contains “changed”", exact: true }))
      .toBeInTheDocument();
    expect(page.getByRole("list", { name: "Active filters" }).getByRole("listitem").elements()).toHaveLength(247);
    await expect.element(popup()).not.toBeInTheDocument();
  });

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
    await expect.element(filterControl()).toBeDisabled();
  });
});

const toolbarOf = () => document.querySelector("[data-slot=toolbar]") as HTMLElement;
const filtersLine = () => document.querySelector("[role=group][aria-label=Filters]") as HTMLElement | null;
const box = (element: Element) => element.getBoundingClientRect();

describe("the toolbar's filter, sort and group controls", () => {
  it("are ghost controls of 28 px with an icon, in the toolbar's right group, before the actions", async () => {
    seed();
    await renderApp("/projects/p1/list");
    await expect.element(page.getByRole("button", { name: "Write docs" })).toBeInTheDocument();
    const end = toolbarOf().querySelector("[data-slot=toolbar-end]") as HTMLElement;
    const names = ["Filter", "Sort", "Group"].map((name) => {
      const control = page.getByRole("button", { name, exact: true }).element() as HTMLElement;
      expect(end.contains(control)).toBe(true);
      expect(box(control).height).toBe(28);
      expect(control.querySelector("svg")).not.toBeNull();
      expect(control.className).not.toMatch(/\bborder-input\b|\bbg-popover\b/);
      return control;
    });
    const newItem = page.getByRole("button", { name: "New item", exact: true }).element();
    for (const control of names) {
      expect(box(control).right).toBeLessThanOrEqual(box(newItem).left);
    }
    expect(toolbarOf().scrollWidth).toBeLessThanOrEqual(toolbarOf().clientWidth);
    expect(box(toolbarOf()).height).toBe(40);
  });

  it("name themselves with a tooltip, and show what is set on them", async () => {
    seed();
    await renderApp(
      filterUrl("/projects/p1/list", [{ field: "kind", is: ["task"] }], "&sort=title,priority&group=status"),
    );
    await expect.element(page.getByRole("button", { name: "Fix login" })).toBeInTheDocument();
    const filter = page.getByRole("button", { name: "Filter 1", exact: true });
    const sort = page.getByRole("button", { name: "Sort 2", exact: true });
    const group = page.getByRole("button", { name: "Group Status", exact: true });
    await expect.element(filter).toBeInTheDocument();
    await expect.element(sort).toBeInTheDocument();
    await expect.element(group).toBeInTheDocument();
    for (const [control, tip] of [
      [filter, "Filter items"],
      [sort, "Sort items"],
      [group, "Group items"],
    ] as const) {
      await control.hover();
      await expect
        .poll(() => document.querySelector("[data-slot=tooltip-popup]")?.textContent)
        .toBe(tip);
      await userEvent.unhover(control);
    }
    // A control with a setting shows it as a small count.
    expect(filter.element().querySelector("[data-slot=count]")?.textContent).toBe("1");
    expect(sort.element().querySelector("[data-slot=count]")?.textContent).toBe("2");
    expect(group.element().querySelector("[data-slot=count]")?.textContent).toBe("Status");
  });

  it("show no count while nothing is set", async () => {
    seed();
    await renderApp("/projects/p1/list");
    await expect.element(page.getByRole("button", { name: "Write docs" })).toBeInTheDocument();
    for (const name of ["Filter", "Sort", "Group"]) {
      const control = page.getByRole("button", { name, exact: true }).element();
      expect(control.querySelector("[data-slot=count]")).toBeNull();
    }
  });

  it("are only the filter on the board", async () => {
    seed();
    await renderApp("/projects/p1/board");
    await expect.element(page.getByRole("region", { name: "In progress" })).toBeInTheDocument();
    await expect.element(filterControl()).toBeInTheDocument();
    expect(page.getByRole("button", { name: /^Sort/ }).elements()).toHaveLength(0);
    expect(page.getByRole("button", { name: /^Group/ }).elements()).toHaveLength(0);
  });

  it("open the field picker as a menu of 32 px items with 14 px icons, from the keyboard", async () => {
    seed();
    await renderApp("/projects/p1/list");
    await expect.element(page.getByRole("button", { name: "Write docs" })).toBeInTheDocument();
    (filterControl().element() as HTMLElement).focus();
    await userEvent.keyboard("{Enter}");
    const items = page.getByRole("menuitem");
    await expect.element(items.first()).toBeInTheDocument();
    // The menu takes the focus a frame after it appears, and a key sent before that goes to the control.
    await expect.poll(() => document.activeElement?.closest("[role=menu]")).not.toBeNull();
    expect(items.elements()).toHaveLength(8);
    for (const item of items.elements()) {
      expect(box(item).height).toBe(32);
      const icon = item.querySelector("svg") as SVGElement;
      expect(box(icon).width).toBe(14);
    }
    await userEvent.keyboard("{ArrowDown}{ArrowDown}{Enter}");
    // The third field (Assignee) opens its editor, and Escape returns to the control.
    await expect.element(popup().getByText("Assignee", { exact: true })).toBeInTheDocument();
    await userEvent.keyboard("{Escape}");
    await expect.element(popup()).not.toBeInTheDocument();
    await expect.element(filterControl()).toHaveFocus();
  });

  it("show the editor's options as 32 px rows", async () => {
    seed();
    await renderApp("/projects/p1/list");
    await expect.element(page.getByRole("button", { name: "Write docs" })).toBeInTheDocument();
    await addFilter("Status");
    const row = popup().getByRole("checkbox", { name: "In progress" }).element().closest("label");
    // The popup scales in while it opens.
    await expect.poll(() => box(row as HTMLElement).height).toBe(32);
  });

  it("keep their window at 1024 px: the toolbar does not wrap", async () => {
    seed();
    await page.viewport(1024, 800);
    await renderApp(
      filterUrl("/projects/p1/list", [{ field: "kind", is: ["task"] }], "&sort=title&group=status"),
    );
    await expect.element(page.getByRole("button", { name: "Fix login" })).toBeInTheDocument();
    expect(box(toolbarOf()).height).toBe(40);
    expect(toolbarOf().scrollWidth).toBeLessThanOrEqual(toolbarOf().clientWidth);
  });
});

describe("the line of active conditions", () => {
  it("is not there without a condition, and sits under the toolbar with one", async () => {
    seed();
    const { router } = await renderApp("/projects/p1/list");
    await expect.element(page.getByRole("button", { name: "Write docs" })).toBeInTheDocument();
    expect(filtersLine()).toBeNull();
    expect(page.getByRole("button", { name: "Clear filters" }).elements()).toHaveLength(0);

    await addFilter("Kind");
    await popup().getByRole("checkbox", { name: "Task" }).click();
    await popup().getByRole("button", { name: "Apply" }).click();
    await expect.element(page.getByRole("button", { name: "Kind is Task" })).toBeInTheDocument();
    const line = filtersLine() as HTMLElement;
    expect(box(line).top).toBeGreaterThanOrEqual(box(toolbarOf()).bottom);
    expect(box(line).height).toBeLessThanOrEqual(44);
    expect(router.state.location.search.filter).toEqual({ v: 1, all: [{ field: "kind", is: ["task"] }] });

    // Removing the last condition takes the line away.
    await page.getByRole("button", { name: "Remove filter: Kind is Task" }).click();
    await expect.poll(() => filtersLine()).toBeNull();
  });

  it("draws each condition as one 22 px chip with a named remove button, and Clear filters at the end", async () => {
    seed();
    await renderApp(
      filterUrl("/projects/p1/list", [
        { field: "status", is: [TODO] },
        { not: true, field: "title", contains: "login" },
      ]),
    );
    await expect.element(page.getByRole("button", { name: "Status is To do" })).toBeInTheDocument();
    const line = filtersLine() as HTMLElement;
    const chips = line.querySelectorAll("[data-slot=chip]");
    expect(chips).toHaveLength(2);
    for (const chip of chips) {
      expect(box(chip).height).toBe(22);
      expect(chip.querySelectorAll("button")).toHaveLength(2);
    }
    expect(chips[1]?.textContent).toBe("Title does not contain “login”");
    await expect
      .element(page.getByRole("button", { name: "Remove filter: Title does not contain “login”" }))
      .toBeInTheDocument();
    const clear = page.getByRole("button", { name: "Clear filters" }).element();
    expect(line.lastElementChild).toBe(clear);
    expect(box(clear).left).toBeGreaterThanOrEqual(box(chips[1] as Element).right);
  });

  it("names the remove button with a tooltip, and removes from the keyboard", async () => {
    const shell = seed();
    await renderApp(filterUrl("/projects/p1/list", [{ field: "kind", is: ["epic"] }]));
    const remove = page.getByRole("button", { name: "Remove filter: Kind is Epic" });
    await expect.element(remove).toBeInTheDocument();
    await remove.hover();
    await expect
      .poll(() => document.querySelector("[data-slot=tooltip-popup]")?.textContent)
      .toBe("Remove filter");
    await userEvent.unhover(remove);
    // Tab from the chip's text reaches the remove button, with a visible focus ring.
    (page.getByRole("button", { name: "Kind is Epic", exact: true }).element() as HTMLElement).focus();
    await userEvent.keyboard("{Tab}");
    expect(document.activeElement).toBe(remove.element());
    expect(getComputedStyle(remove.element()).boxShadow).not.toBe("none");
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => filtersLine()).toBeNull();
    expect(parts(last(shell))).toEqual(BASE);
  });

  it("opens a chip's editor from the keyboard", async () => {
    seed();
    await renderApp(filterUrl("/projects/p1/list", [{ field: "status", is: [TODO] }]));
    const chip = page.getByRole("button", { name: "Status is To do", exact: true });
    await expect.element(chip).toBeInTheDocument();
    (chip.element() as HTMLElement).focus();
    await userEvent.keyboard("{Enter}");
    await expect.element(popup().getByRole("checkbox", { name: "To do" })).toBeChecked();
  });

  it("lets the conditions wrap onto further lines at 1024 px without moving the toolbar", async () => {
    seed();
    await page.viewport(1024, 800);
    const many: Condition[] = Array.from({ length: 12 }, (_, index) => ({
      field: "title",
      contains: `a long piece of text number ${index}`,
    }));
    await renderApp(filterUrl("/projects/p1/list", many));
    await expect
      .element(page.getByRole("button", { name: "Title contains “a long piece of text number 0”" }))
      .toBeInTheDocument();
    const line = filtersLine() as HTMLElement;
    const tops = new Set([...line.querySelectorAll("[data-slot=chip]")].map((chip) => box(chip).top));
    expect(tops.size).toBeGreaterThan(1);
    expect(line.scrollWidth).toBeLessThanOrEqual(line.clientWidth);
    expect(box(toolbarOf()).height).toBe(40);
    expect(toolbarOf().scrollWidth).toBeLessThanOrEqual(toolbarOf().clientWidth);
    // The list still fills what is left of the window and scrolls inside it.
    expect(document.documentElement.scrollHeight).toBeLessThanOrEqual(window.innerHeight);
  });

  it("says in the line that the filters are unavailable when the project's lookups cannot be read, and the control is disabled", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_query:list_workflows",
      refuse({ kind: "storage", message: "the index is unreadable" }),
    );
    await renderApp(filterUrl("/projects/p1/list", [{ field: "kind", is: ["task"] }]));
    await expect
      .element(
        page.getByText("The filters are not available until the project's workflow and people are loaded."),
      )
      .toBeInTheDocument();
    await expect.element(filterControl()).toBeDisabled();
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
    await page.getByRole("button", { name: "Sort 1" }).click();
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
    await page.getByRole("button", { name: "Sort 8" }).click();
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
    await expect.element(page.getByText("The item you added does not match the active filters, so it is not shown.")).not.toBeInTheDocument();
    expect(router.state.location.search.filter).toBeUndefined();
  });

  it("shows the notice as a one-line strip with Clear filters as its one action", async () => {
    seed();
    await renderApp(filterUrl("/projects/p1/list", [{ field: "status", is: [DOING] }]));
    await expect.element(page.getByRole("button", { name: "Fix login" })).toBeInTheDocument();
    await quickAdd("Brand new");
    const notice = page.getByRole("alert");
    await expect.element(notice).toBeInTheDocument();
    const strip = notice.element() as HTMLElement;
    expect(strip.getAttribute("data-slot")).toBe("alert");
    expect(strip.querySelectorAll("button")).toHaveLength(1);
    expect(strip.querySelector("button")?.textContent).toBe("Clear filters");
    expect(strip.getBoundingClientRect().height).toBeLessThanOrEqual(44);
  });

  it("says nothing when the new item is shown", async () => {
    const shell = seed();
    await renderApp(filterUrl("/projects/p1/list", [{ field: "priority", is: ["urgent"] }]));
    await expect.element(page.getByRole("button", { name: "Fix login" })).toBeInTheDocument();
    await quickAdd("Visible one");
    await expect.element(page.getByRole("button", { name: "Visible one" })).toBeInTheDocument();
    // The notice is drawn from the answer of a request the list does not wait for (it is not a
    // query of the client, so there is no state to wait on): wait for the request, then watch.
    // The text has to be given whole: a part of it does not match the notice, whose "added" is a
    // text of its own.
    await expect
      .poll(() => parts(last(shell)))
      .toContainEqual(predicate({ type: "title", op: "equals", value: "Visible one" }));
    await expectNeverShown(page.getByText("The item you added does not match the active filters, so it is not shown."));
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

/** The project's custom fields: one of each kind the filter bar and the sort menu treat differently. */
const CUSTOM_FIELDS = [
  field("f-budget", "Budget", "number"),
  field("f-client", "Client", "text"),
  field("f-tier", "Tier", "single_select", ["Gold", "Silver"]),
  field("f-tags", "Tags", "multi_select", ["a", "b"]),
  field("f-owner", "Owner", "person"),
];

function seedFields(fields = CUSTOM_FIELDS): Shell {
  const shell = seed();
  shell.state.fields.push(...fields);
  return shell;
}

const custom = (fieldId: string, op: object, not?: true) =>
  ({ ...(not ? { not } : {}), field: "custom", fieldId, op }) as Condition;

describe("custom fields in the filter bar", () => {
  it("offers the project's fields in the add-condition menu on the list and the board, after the built-in ones", async () => {
    for (const view of ["list", "board"]) {
      seedFields();
      await renderApp(`/projects/p1/${view}`);
      await expect.element(filterControl()).toBeEnabled();
      await filterControl().click();
      const names = () => page.getByRole("menuitem").elements().map((item) => item.textContent);
      await expect.poll(names).toEqual([
        "Status",
        "Status category",
        "Assignee",
        "Priority",
        "Kind",
        "Start date",
        "Due date",
        "Title",
        "Budget",
        "Client",
        "Tier",
        "Tags",
        "Owner",
      ]);
      await cleanup();
      clearMocks();
    }
  });

  it("sends a number comparison on a field as the core's custom predicate and shows it as a chip", async () => {
    const shell = seedFields();
    const { router } = await renderApp("/projects/p1/list");
    await expect.element(page.getByRole("button", { name: "Write docs" })).toBeInTheDocument();
    await addFilter("Budget");
    await popup().getByRole("radio", { name: "Greater than" }).click();
    await popup().getByLabelText("Number").fill("5");
    await popup().getByRole("button", { name: "Apply" }).click();
    await expect
      .element(page.getByRole("button", { name: "Budget is greater than 5", exact: true }))
      .toBeInTheDocument();
    await expect
      .poll(() => parts(last(shell)))
      .toEqual([
        ...BASE,
        predicate({ type: "custom", field: "f-budget", op: { type: "number", op: "greater", value: 5 } }),
      ]);
    expect(router.state.location.search.filter).toEqual({
      v: 1,
      all: [custom("f-budget", { type: "number", op: "greater", value: 5 })],
    });
  });

  it("sends the chosen options of a select field, negated, and edits the chip in place", async () => {
    const shell = seedFields();
    await renderApp("/projects/p1/list");
    await expect.element(page.getByRole("button", { name: "Write docs" })).toBeInTheDocument();
    await addFilter("Tier");
    await popup().getByRole("checkbox", { name: "Silver" }).click();
    await popup().getByRole("checkbox", { name: "Negate this condition" }).click();
    await popup().getByRole("button", { name: "Apply" }).click();
    const chip = page.getByRole("button", { name: "Tier is not Silver", exact: true });
    await expect.element(chip).toBeInTheDocument();
    await expect
      .poll(() => parts(last(shell)).at(-1))
      .toEqual({
        type: "not",
        value: predicate({ type: "custom", field: "f-tier", op: { type: "options", options: ["f-tier-o2"] } }),
      });

    await chip.click();
    await popup().getByRole("checkbox", { name: "Gold" }).click();
    await popup().getByRole("button", { name: "Apply" }).click();
    await expect
      .element(page.getByRole("button", { name: "Tier is not Silver, Gold", exact: true }))
      .toBeInTheDocument();
  });

  it("shows a condition on a field that is deleted, or has another type now, as no longer available, and it can be removed", async () => {
    const shell = seedFields();
    // `Budget` is a number field now: a text operator on it matches no node, while "is empty" still fits.
    const stale = [
      custom("f-gone", { type: "text", op: "contains", value: "x" }),
      custom("f-budget", { type: "text", op: "contains", value: "x" }),
      custom("f-budget", { type: "is_empty" }),
    ];
    const { router } = await renderApp(filterUrl("/projects/p1/list", stale));
    await expect
      .element(page.getByRole("button", { name: "Remove filter: Budget is empty" }))
      .toBeInTheDocument();
    const removers = page.getByRole("button", { name: "Remove filter: Field no longer available" });
    expect(removers.elements()).toHaveLength(2);
    // The query still carries them, as the core reads them: the filter shows what is asked.
    expect(parts(last(shell))).toHaveLength(BASE.length + 3);
    // They offer no editor, only their removal.
    expect(page.getByRole("button", { name: "Field no longer available" }).elements()).toHaveLength(0);

    await removers.first().click();
    await removers.first().click();
    await expect.poll(() => router.state.location.search.filter).toEqual({
      v: 1,
      all: [custom("f-budget", { type: "is_empty" })],
    });
    await expect.element(page.getByText("Field no longer available")).not.toBeInTheDocument();
    expect(parts(last(shell))).toEqual([
      ...BASE,
      predicate({ type: "custom", field: "f-budget", op: { type: "is_empty" } }),
    ]);
  });

  it("offers the built-in conditions only when no custom field is enabled", async () => {
    seedFields([]);
    const { client } = await renderApp("/projects/p1/list");
    await expect.element(page.getByRole("button", { name: "Write docs" })).toBeInTheDocument();
    await filterControl().click();
    await expect.element(page.getByRole("menuitem", { name: "Title", exact: true })).toBeInTheDocument();
    // The menus show the custom fields once the read of them is answered, and say so until then.
    await answersDrawn(client);
    expect(page.getByRole("menuitem").elements()).toHaveLength(8);
    expect(page.getByText("Custom fields").elements()).toHaveLength(0);
    await userEvent.keyboard("{Escape}");
    await page.getByRole("button", { name: "Sort", exact: true }).click();
    await expect.element(popup().getByText("Add a sort key")).toBeInTheDocument();
    expect(page.getByText("Custom fields").elements()).toHaveLength(0);
  });

  it("says that the fields are loading and offers the built-in conditions meanwhile", async () => {
    const shell = seedFields();
    let release = () => {};
    shell.state.gates.set(
      "core_query:list_fields",
      new Promise<void>((resolve) => (release = resolve)),
    );
    await renderApp("/projects/p1/list");
    await expect.element(page.getByRole("button", { name: "Write docs" })).toBeInTheDocument();
    await expect.element(filterControl()).toBeEnabled();
    await filterControl().click();
    await expect.element(page.getByText("Loading custom fields…")).toBeInTheDocument();
    expect(page.getByRole("menuitem").elements()).toHaveLength(8);
    release();
    await expect.element(page.getByRole("menuitem", { name: "Budget", exact: true })).toBeInTheDocument();
    await expect.element(page.getByText("Loading custom fields…")).not.toBeInTheDocument();
  });

  it("shows a hint when the fields cannot be read, keeps the built-in conditions usable and does not call a condition unavailable", async () => {
    const shell = seedFields();
    shell.state.failNext.set(
      "core_query:list_fields",
      refuse({ kind: "storage", message: "the index is unreadable" }),
    );
    await renderApp(
      filterUrl("/projects/p1/list", [custom("f-budget", { type: "is_empty" })]),
    );
    await expect
      .element(page.getByRole("button", { name: "Remove filter: Custom field condition" }))
      .toBeInTheDocument();
    expect(page.getByText("Field no longer available").elements()).toHaveLength(0);
    await expect.element(filterControl()).toBeEnabled();
    await filterControl().click();
    await expect
      .element(page.getByText("The custom fields could not be loaded. The built-in conditions still work."))
      .toBeInTheDocument();
    expect(page.getByRole("menuitem").elements()).toHaveLength(8);
    await page.getByRole("menuitem", { name: "Title", exact: true }).click();
    await popup().getByLabelText("Title contains").fill("login");
    await popup().getByRole("button", { name: "Apply" }).click();
    await expect
      .element(page.getByRole("button", { name: "Title contains “login”", exact: true }))
      .toBeInTheDocument();
    await expect
      .poll(() => parts(last(shell)).at(-1))
      .toEqual(predicate({ type: "title", op: "contains", value: "login" }));
  });
});

describe("custom fields in the sort menu", () => {
  it("sends a custom field as the core's custom sort key and keeps it in the URL", async () => {
    const shell = seedFields();
    const { router } = await renderApp("/projects/p1/list");
    await expect.element(page.getByRole("button", { name: "Write docs" })).toBeInTheDocument();

    await page.getByRole("button", { name: "Sort", exact: true }).click();
    // A multi select and a person field have no order, so the menu does not offer them.
    await expect.element(popup().getByRole("button", { name: "Budget", exact: true })).toBeInTheDocument();
    for (const name of ["Tags", "Owner"]) {
      expect(popup().getByRole("button", { name, exact: true }).elements()).toHaveLength(0);
    }
    await popup().getByRole("button", { name: "Budget", exact: true }).click();
    await popup().getByRole("button", { name: "Title", exact: true }).click();
    await popup().getByRole("button", { name: "Budget: ascending, change direction" }).click();
    await expect
      .poll(() => last(shell).sort)
      .toEqual([
        { key: { type: "custom", field: "f-budget" }, direction: "descending" },
        { key: { type: "title" }, direction: "ascending" },
      ]);
    expect(router.state.location.search).toMatchObject({
      sort: "custom:f-budget,title",
      dir: "descending,ascending",
    });
    await expect.element(popup().getByText("1. Budget")).toBeInTheDocument();
    await expect
      .element(popup().getByRole("button", { name: "Budget", exact: true }))
      .not.toBeInTheDocument();

    await popup().getByRole("button", { name: "Remove Budget" }).click();
    await expect
      .poll(() => last(shell).sort)
      .toEqual([{ key: { type: "title" }, direction: "ascending" }]);
  });

  it("shows a key on a field that is gone as no longer available, and it can be removed", async () => {
    const shell = seedFields();
    await renderApp("/projects/p1/list?sort=custom:f-gone,f-owner,title");
    await expect.element(page.getByRole("button", { name: "Write docs" })).toBeInTheDocument();
    expect(last(shell).sort).toEqual([
      { key: { type: "custom", field: "f-gone" }, direction: "ascending" },
      { key: { type: "title" }, direction: "ascending" },
    ]);
    await page.getByRole("button", { name: "Sort 2" }).click();
    await expect.element(popup().getByText("1. Field no longer available")).toBeInTheDocument();
    await popup().getByRole("button", { name: "Remove Field no longer available" }).click();
    await expect
      .poll(() => last(shell).sort)
      .toEqual([{ key: { type: "title" }, direction: "ascending" }]);
  });

  it("says that the fields are loading, and when they cannot be read, and keeps the built-in keys", async () => {
    const shell = seedFields();
    shell.state.failNext.set(
      "core_query:list_fields",
      refuse({ kind: "storage", message: "the index is unreadable" }),
    );
    await renderApp("/projects/p1/list?sort=custom:f-budget");
    await expect.element(page.getByRole("button", { name: "Write docs" })).toBeInTheDocument();
    await page.getByRole("button", { name: "Sort 1" }).click();
    await expect.element(popup().getByText("1. Custom field")).toBeInTheDocument();
    await expect
      .element(popup().getByText("The custom fields could not be loaded. The built-in keys still work."))
      .toBeInTheDocument();
    await popup().getByRole("button", { name: "Title", exact: true }).click();
    await expect
      .poll(() => last(shell).sort)
      .toEqual([
        { key: { type: "custom", field: "f-budget" }, direction: "ascending" },
        { key: { type: "title" }, direction: "ascending" },
      ]);
  });

  it("says that the fields are loading", async () => {
    const shell = seedFields();
    let release = () => {};
    shell.state.gates.set(
      "core_query:list_fields",
      new Promise<void>((resolve) => (release = resolve)),
    );
    await renderApp("/projects/p1/list");
    await expect.element(page.getByRole("button", { name: "Write docs" })).toBeInTheDocument();
    await page.getByRole("button", { name: "Sort", exact: true }).click();
    await expect.element(popup().getByText("Loading custom fields…")).toBeInTheDocument();
    await expect.element(popup().getByRole("button", { name: "Title", exact: true })).toBeInTheDocument();
    release();
    await expect.element(popup().getByRole("button", { name: "Budget", exact: true })).toBeInTheDocument();
  });
});
