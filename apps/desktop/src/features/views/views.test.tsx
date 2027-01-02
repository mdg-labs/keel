// The sidebar is hidden below the `md` breakpoint, and the bars are sized by the stylesheet.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { readLastView, storeLastOpen, storeLastView } from "@/features/shell/device-state";
import { renderApp } from "@/features/shell/render-app";
import type { Filter_Serialize, SavedView_Serialize } from "@/lib/bindings.gen";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node, person, refuse, savedView, workflow } from "@/test/mock-core";

type Shell = ReturnType<typeof installMockCore>;

const TODO = "s-todo";
const DOING = "s-doing";
const DONE = "s-done";

const and = (...value: Filter_Serialize[]): Filter_Serialize => ({ type: "and", value });
const statusIs = (...statuses: string[]): Filter_Serialize => ({
  type: "predicate",
  value: { type: "status", statuses },
});

/** A shell with the projects `p1` and `p2`, a workflow, a person and three tasks. */
function seed(options: { readOnly?: boolean } = {}): Shell {
  const shell = installMockCore(options);
  const keel = node("p1", "project", "KEEL", "Keel");
  keel.workflow = "w1";
  shell.state.projects.push(keel, node("p2", "project", "WEB", "Website"));
  shell.state.workflows.push(
    workflow("w1", [
      { id: TODO, name: "To do", category: "todo", color: "#6b7280" },
      { id: DOING, name: "In progress", category: "in_progress", color: "#3b82f6" },
      { id: DONE, name: "Done", category: "done", color: "#22c55e" },
    ]),
  );
  shell.state.people.push(person("u1", "Ada Lovelace"));
  for (const [id, title, status] of [
    ["i1", "Write docs", TODO],
    ["i2", "Fix login", DOING],
  ] as const) {
    const item = node(id, "task", `KEEL-${id}`, title);
    item.status = status;
    shell.state.items.push(item);
  }
  return shell;
}

/** A view of the project `p1` that shows what is in progress, grouped by priority and sorted by due date. */
function openWork(parts: Partial<SavedView_Serialize> = {}): SavedView_Serialize {
  return savedView("v1", "Open work", {
    scope: { type: "project", project: "p1" },
    filter: and(statusIs(DOING)),
    sort: [{ key: { type: "due_date" }, direction: "descending" }],
    group_by: { type: "priority" },
    rank: "10",
    ...parts,
  });
}

type Sent = Record<string, unknown>;

function sent(shell: Shell, type: string): Sent[] {
  return shell
    .callsOf(`core_execute:${type}`)
    .map((call) => (call.payload as { command: Sent }).command);
}

function lastItemsQuery(shell: Shell) {
  const calls = shell.callsOf("core_query:items");
  return (calls.at(-1)?.payload as { query: { filter: { value: unknown[] } } }).query;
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

const sidebar = () => document.querySelector("[data-slot=sidebar]") as HTMLElement;
const viewLink = (name: string) => page.getByRole("link", { name, exact: true });
const strip = () => page.getByRole("group", { name: "Saved view" });
const dialog = () => page.getByRole("dialog");

beforeEach(async () => {
  await page.viewport(1280, 800);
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

describe("saving a view", () => {
  it("sends CreateView with the kind, scope, filter, sort, grouping and columns on screen, and opens the new view", async () => {
    const shell = seed();
    const filter = encodeURIComponent(
      JSON.stringify({ v: 1, all: [{ field: "status", is: [DOING] }] }),
    );
    const { router } = await renderApp(
      `/projects/p1/list?filter=${filter}&sort=due_date&dir=descending&group=priority`,
    );
    await page.getByRole("button", { name: "Save view", exact: true }).click();
    await expect.element(dialog()).toBeInTheDocument();

    await dialog().getByRole("button", { name: "Save view", exact: true }).click();
    await expect.element(page.getByText("Enter a name.")).toBeInTheDocument();
    expect(sent(shell, "create_view")).toEqual([]);

    await dialog().getByRole("textbox", { name: "Name" }).fill("  Open work  ");
    await dialog().getByRole("button", { name: "Save view", exact: true }).click();
    await expect.element(strip().getByText("Open work", { exact: true })).toBeInTheDocument();

    expect(sent(shell, "create_view")).toEqual([
      {
        type: "create_view",
        name: "Open work",
        kind: "list",
        scope: { type: "project", project: "p1" },
        filter: and(statusIs(DOING)),
        sort: [{ key: { type: "due_date" }, direction: "descending" }],
        group_by: { type: "priority" },
        columns: [],
      },
    ]);
    expect(router.state.location.search).toMatchObject({ view: "v1", group: "priority" });
    expect(page.getByText("Modified").elements()).toEqual([]);
  });

  it("saves a board view for the whole workspace when asked to", async () => {
    const shell = seed();
    await renderApp("/projects/p1/board");
    await page.getByRole("button", { name: "Save view", exact: true }).click();
    await dialog().getByRole("textbox", { name: "Name" }).fill("Everything");
    await dialog().getByRole("radio", { name: "Every project in the workspace" }).click();
    await dialog().getByRole("button", { name: "Save view", exact: true }).click();
    await expect.element(strip().getByText("Everything", { exact: true })).toBeInTheDocument();

    expect(sent(shell, "create_view")).toEqual([
      {
        type: "create_view",
        name: "Everything",
        kind: "board",
        scope: { type: "workspace" },
        filter: and(),
        sort: [],
        group_by: null,
        columns: [],
      },
    ]);
  });

  it("keeps the dialog open and shows what the core refused", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:create_view",
      refuse({ kind: "validation", message: "invalid: the view's filter or sort is beyond the limits" }),
    );
    await renderApp("/projects/p1/list");
    await page.getByRole("button", { name: "Save view", exact: true }).click();
    await dialog().getByRole("textbox", { name: "Name" }).fill("Open work");
    await dialog().getByRole("button", { name: "Save view", exact: true }).click();
    await expect
      .element(dialog().getByText("invalid: the view's filter or sort is beyond the limits"))
      .toBeInTheDocument();
    expect(shell.state.views).toEqual([]);
  });

  it("is off in a read-only workspace", async () => {
    const shell = installMockCore({ readOnly: true });
    shell.state.projects.push(node("p1", "project", "KEEL", "Keel"));
    await renderApp("/projects/p1/list");
    await expect
      .element(page.getByRole("button", { name: "Save view", exact: true }))
      .toBeDisabled();
  });
});

describe("opening a view", () => {
  it("applies its filter, sort and grouping to the route when its link in the sidebar is followed", async () => {
    const shell = seed();
    shell.state.views.push(openWork());
    const { router } = await renderApp("/projects/p1/list");
    await viewLink("Open work").click();

    await expect.element(strip().getByText("Open work", { exact: true })).toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/projects/p1/list");
    expect(router.state.location.search).toMatchObject({
      view: "v1",
      filter: { v: 1, all: [{ field: "status", is: [DOING] }] },
      sort: "due_date",
      dir: "descending",
      group: "priority",
    });
    await expect.poll(() => JSON.stringify(lastItemsQuery(shell).filter)).toContain(DOING);
    expect(page.getByText("Modified").elements()).toEqual([]);
  });

  it("applies the state of a view that a URL names, which carries no state of its own", async () => {
    const shell = seed();
    shell.state.views.push(openWork());
    const { router } = await renderApp("/projects/p1/list?view=v1");
    await expect
      .poll(() => router.state.location.search)
      .toMatchObject({ sort: "due_date", dir: "descending", group: "priority" });
    await expect.poll(() => JSON.stringify(lastItemsQuery(shell).filter)).toContain(DOING);
    expect(page.getByText("Modified").elements()).toEqual([]);
  });

  it("opens a board view on the board", async () => {
    const shell = seed();
    shell.state.views.push(openWork({ kind: "board", group_by: null, sort: [] }));
    const { router } = await renderApp("/projects/p1/list");
    await viewLink("Open work").click();
    await expect.element(strip().getByText("Open work", { exact: true })).toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/projects/p1/board");
  });

  it("opens a workspace view in the project that is open", async () => {
    const shell = seed();
    shell.state.views.push(savedView("v2", "Everything in progress", { filter: and(statusIs(DOING)) }));
    const { router } = await renderApp("/projects/p2/list");
    await viewLink("Everything in progress").click();
    await expect
      .element(strip().getByText("Everything in progress", { exact: true }))
      .toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/projects/p2/list");
    expect(router.state.location.search).toMatchObject({ view: "v2" });
  });

  it("still opens a view that names a status or a person that is gone, and keeps the condition", async () => {
    const shell = seed();
    shell.state.views.push(
      openWork({
        filter: and(
          statusIs("s-removed"),
          { type: "predicate", value: { type: "assignee", people: ["u-gone"] } },
        ),
      }),
    );
    const { router } = await renderApp("/projects/p1/list?view=v1");
    await expect
      .poll(() => router.state.location.search)
      .toMatchObject({
        filter: {
          v: 1,
          all: [
            { field: "status", is: ["s-removed"] },
            { field: "assignee", is: ["u-gone"] },
          ],
        },
      });
    await expect.element(strip().getByText("Open work", { exact: true })).toBeInTheDocument();
    expect(page.getByRole("alert").elements()).toEqual([]);
  });

  it("says when a view has conditions the list cannot show", async () => {
    const shell = seed();
    shell.state.views.push(
      openWork({
        filter: and(statusIs(DOING), {
          type: "predicate",
          value: { type: "project", projects: ["p1"] },
        }),
        group_by: { type: "custom", field: "f1" },
      }),
    );
    await renderApp("/projects/p1/list?view=v1");
    await expect
      .element(strip().getByText("Some of this view's conditions cannot be shown here", { exact: false }))
      .toBeInTheDocument();
    expect(page.getByText("Modified").elements()).toEqual([]);
  });

  it("does not show a view of another kind, or of another project, as the open one", async () => {
    const shell = seed();
    shell.state.views.push(
      openWork(),
      savedView("v2", "Elsewhere", { scope: { type: "project", project: "p2" } }),
    );
    await renderApp("/projects/p1/board?view=v1");
    await expect
      .element(strip().getByText("This view cannot be shown here.", { exact: true }))
      .toBeInTheDocument();
    await page.getByRole("button", { name: "Close view" }).click();
    expect(page.getByRole("group", { name: "Saved view" }).elements()).toEqual([]);

    await renderApp("/projects/p1/list?view=v2");
    await expect
      .element(strip().getByText("This view cannot be shown here.", { exact: true }))
      .toBeInTheDocument();
  });
});

describe("a view whose state was changed", () => {
  async function openView(shell: Shell) {
    shell.state.views.push(openWork());
    const opened = await renderApp("/projects/p1/list");
    await viewLink("Open work").click();
    await expect.element(strip().getByText("Open work", { exact: true })).toBeInTheDocument();
    return opened;
  }

  async function groupBy(name: string) {
    await page.getByRole("button", { name: /^Group/ }).click();
    await page.getByRole("menuitemradio", { name, exact: true }).click();
    // A choice in a radio group leaves the menu open.
    await userEvent.keyboard("{Escape}");
  }

  it("is marked modified, and Update view sends UpdateView with the state on screen", async () => {
    const shell = seed();
    await openView(shell);
    await groupBy("Status");
    await expect.element(strip().getByText("Modified", { exact: true })).toBeInTheDocument();

    await strip().getByRole("button", { name: "Update view" }).click();
    await expect.element(page.getByText("Modified")).not.toBeInTheDocument();
    expect(sent(shell, "update_view")).toEqual([
      {
        type: "update_view",
        id: "v1",
        filter: { type: "set", value: and(statusIs(DOING)) },
        sort: { type: "set", value: [{ key: { type: "due_date" }, direction: "descending" }] },
        group_by: { type: "set", value: { type: "status" } },
        columns: { type: "keep" },
      },
    ]);
    expect(shell.state.views[0]?.group_by).toEqual({ type: "status" });
  });

  it("is put back by Reset, which sends nothing", async () => {
    const shell = seed();
    const { router } = await openView(shell);
    await groupBy("Status");
    await expect.element(strip().getByText("Modified", { exact: true })).toBeInTheDocument();
    expect(router.state.location.search).toMatchObject({ group: "status" });

    await strip().getByRole("button", { name: "Reset" }).click();
    await expect.element(page.getByText("Modified")).not.toBeInTheDocument();
    expect(router.state.location.search).toMatchObject({
      group: "priority",
      sort: "due_date",
      dir: "descending",
    });
    expect(sent(shell, "update_view")).toEqual([]);
  });

  it("keeps the marker and says why when the core refuses the update", async () => {
    const shell = seed();
    await openView(shell);
    await groupBy("Status");
    shell.state.failNext.set(
      "core_execute:update_view",
      refuse({ kind: "validation", message: "invalid: view v1 is deleted" }),
    );
    await strip().getByRole("button", { name: "Update view" }).click();
    await expect.element(page.getByRole("alert")).toHaveTextContent("invalid: view v1 is deleted");
    await expect.element(strip().getByText("Modified", { exact: true })).toBeInTheDocument();
  });

  it("is not marked modified for a relative date preset the view stores as dates", async () => {
    const shell = seed();
    const overdue = encodeURIComponent(
      JSON.stringify({ v: 1, all: [{ field: "due", date: { op: "overdue" } }] }),
    );
    await renderApp(`/projects/p1/list?filter=${overdue}`);
    await page.getByRole("button", { name: "Save view", exact: true }).click();
    await dialog().getByRole("textbox", { name: "Name" }).fill("Late");
    await dialog().getByRole("button", { name: "Save view", exact: true }).click();
    await expect.element(strip().getByText("Late", { exact: true })).toBeInTheDocument();
    expect(JSON.stringify(shell.state.views[0]?.filter)).toContain("due_date");
    expect(page.getByText("Modified").elements()).toEqual([]);
  });
});

describe("a board view", () => {
  const doing = encodeURIComponent(
    JSON.stringify({ v: 1, all: [{ field: "status", is: [DOING] }] }),
  );
  const listSort = "sort=due_date&dir=descending&group=priority";
  const removeFilter = () => page.getByRole("button", { name: "Remove filter: Status is In progress" });

  it("is saved with the filter alone from a board reached from a sorted and grouped list, and is not modified", async () => {
    const shell = seed();
    const { router } = await renderApp(`/projects/p1/list?filter=${doing}&${listSort}`);
    await page.getByRole("link", { name: "Board", exact: true }).click();
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p1/board");
    // The list's sort and grouping are still in the address; the board does not show them.
    expect(router.state.location.search).toMatchObject({ sort: "due_date", group: "priority" });

    await page.getByRole("button", { name: "Save view", exact: true }).click();
    await expect
      .element(dialog().getByText("Keeps the filter that is on screen under a name.", { exact: true }))
      .toBeInTheDocument();
    await dialog().getByRole("textbox", { name: "Name" }).fill("Board of work");
    await dialog().getByRole("button", { name: "Save view", exact: true }).click();
    await expect.element(strip().getByText("Board of work", { exact: true })).toBeInTheDocument();

    expect(sent(shell, "create_view")).toEqual([
      {
        type: "create_view",
        name: "Board of work",
        kind: "board",
        scope: { type: "project", project: "p1" },
        filter: and(statusIs(DOING)),
        sort: [],
        group_by: null,
        columns: [],
      },
    ]);
    expect(router.state.location.search).toMatchObject({ view: "v1", sort: "due_date" });
    expect(page.getByText("Modified").elements()).toEqual([]);
  });

  it("opens from the sidebar with its filter alone in the address, and is not modified", async () => {
    const shell = seed();
    shell.state.views.push(openWork({ kind: "board" }));
    const { router } = await renderApp(`/projects/p1/board?${listSort}`);
    await viewLink("Open work").click();
    await expect.element(strip().getByText("Open work", { exact: true })).toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/projects/p1/board");
    expect(router.state.location.search).toMatchObject({
      view: "v1",
      filter: { v: 1, all: [{ field: "status", is: [DOING] }] },
    });
    for (const key of ["sort", "dir", "group"]) {
      expect(router.state.location.search).not.toHaveProperty(key);
    }
    expect(page.getByText("Modified").elements()).toEqual([]);
  });

  it("starts from its filter when the address carries only the sort of a list", async () => {
    const shell = seed();
    shell.state.views.push(openWork({ kind: "board" }));
    const { router } = await renderApp(`/projects/p1/board?view=v1&${listSort}`);
    await expect
      .poll(() => router.state.location.search)
      .toMatchObject({ filter: { v: 1, all: [{ field: "status", is: [DOING] }] }, sort: "due_date" });
    await expect.element(strip().getByText("Open work", { exact: true })).toBeInTheDocument();
    expect(page.getByText("Modified").elements()).toEqual([]);
  });

  it("is modified by its filter, and Update view keeps the sort and grouping it stores", async () => {
    const shell = seed();
    shell.state.views.push(openWork({ kind: "board" }));
    await renderApp(`/projects/p1/board?view=v1&filter=${doing}&${listSort}`);
    await expect.element(strip().getByText("Open work", { exact: true })).toBeInTheDocument();
    expect(page.getByText("Modified").elements()).toEqual([]);

    await removeFilter().click();
    await expect.element(strip().getByText("Modified", { exact: true })).toBeInTheDocument();
    await strip().getByRole("button", { name: "Update view" }).click();
    await expect.element(page.getByText("Modified")).not.toBeInTheDocument();
    expect(sent(shell, "update_view")).toEqual([
      {
        type: "update_view",
        id: "v1",
        filter: { type: "set", value: and() },
        sort: { type: "keep" },
        group_by: { type: "keep" },
        columns: { type: "keep" },
      },
    ]);
    expect(shell.state.views[0]?.group_by).toEqual({ type: "priority" });
    expect(shell.state.views[0]?.sort).toEqual([
      { key: { type: "due_date" }, direction: "descending" },
    ]);
  });

  it("is put back by Reset, which leaves the sort and grouping of the list in the address", async () => {
    const shell = seed();
    shell.state.views.push(openWork({ kind: "board" }));
    // The list was sorted and grouped otherwise than the view stores.
    const { router } = await renderApp(
      `/projects/p1/board?view=v1&filter=${doing}&sort=title&dir=ascending&group=status`,
    );
    await removeFilter().click();
    await expect.element(strip().getByText("Modified", { exact: true })).toBeInTheDocument();

    await strip().getByRole("button", { name: "Reset" }).click();
    await expect.element(page.getByText("Modified")).not.toBeInTheDocument();
    expect(router.state.location.search).toMatchObject({
      filter: { v: 1, all: [{ field: "status", is: [DOING] }] },
      sort: "title",
      dir: "ascending",
      group: "status",
    });
    expect(sent(shell, "update_view")).toEqual([]);
  });
});

describe("the views in the sidebar", () => {
  it("lists the workspace's views and each project's, in the order the core keeps them", async () => {
    const shell = seed();
    shell.state.views.push(
      openWork({ id: "v1", name: "Second", rank: "20" }),
      openWork({ id: "v3", name: "First", rank: "10" }),
      openWork({ id: "v4", name: "Of the website", scope: { type: "project", project: "p2" } }),
      savedView("v2", "Across everything"),
      savedView("v5", "Removed", { tombstone: { deleted_at: 0, deleted_by: "u1" } }),
    );
    await renderApp("/");
    await expect.element(viewLink("Across everything")).toBeInTheDocument();
    const names = [...sidebar().querySelectorAll("section[aria-label^='Views of'] [data-sidebar=menu-button]")].map(
      (button) => button.textContent?.trim(),
    );
    expect(names).toEqual(["Across everything", "First", "Second", "Of the website"]);
    const labels = [...sidebar().querySelectorAll("section[aria-label^='Views of'] > p")].map(
      (label) => label.textContent,
    );
    expect(labels).toEqual(["Workspace", "Keel", "Website"]);
  });

  it("lists a Gantt view and a calendar view as links to their pages", async () => {
    const shell = seed();
    shell.state.views.push(
      savedView("v1", "Roadmap", { kind: "gantt", rank: "10" }),
      savedView("v2", "Releases", { kind: "calendar", rank: "20" }),
    );
    const { router } = await renderApp("/projects/p1/list");
    await viewLink("Roadmap").click();
    await vi.waitFor(() => expect(router.state.location.pathname).toBe("/projects/p1/gantt"));
    expect(router.state.location.search).toMatchObject({ view: "v1" });

    await viewLink("Releases").click();
    await vi.waitFor(() => expect(router.state.location.pathname).toBe("/projects/p1/calendar"));
    expect(router.state.location.search).toMatchObject({ view: "v2" });
  });

  it("shows rows while the views load", async () => {
    const shell = seed();
    const release = hold(shell, "core_query:list_views");
    await renderApp("/");
    await expect.element(page.getByRole("status", { name: "Loading views" })).toBeInTheDocument();
    shell.state.views.push(savedView("v1", "Everything"));
    release();
    await expect.element(viewLink("Everything")).toBeInTheDocument();
    await expect.element(page.getByRole("status", { name: "Loading views" })).not.toBeInTheDocument();
  });

  it("says there are no saved views yet", async () => {
    seed();
    await renderApp("/");
    await expect.element(page.getByText("No saved views yet", { exact: true })).toBeInTheDocument();
  });

  it("shows the error with a retry, and not the empty state, when the views cannot be read", async () => {
    const shell = seed();
    shell.state.views.push(savedView("v1", "Everything"));
    shell.state.failNext.set(
      "core_query:list_views",
      refuse({ kind: "storage", message: "storage: the views are not readable" }),
    );
    await renderApp("/");
    await expect
      .element(page.getByText("The views could not be loaded", { exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByText("storage: the views are not readable")).toBeInTheDocument();
    expect(page.getByText("No saved views yet").elements()).toEqual([]);

    await page.getByRole("button", { name: "Try again", exact: true }).click();
    await expect.element(viewLink("Everything")).toBeInTheDocument();
    expect(page.getByText("The views could not be loaded").elements()).toEqual([]);
  });
});

describe("the views while the projects cannot be read", () => {
  it("says the views wait for the projects, and neither shows none nor a second error", async () => {
    const shell = seed();
    shell.state.views.push(savedView("v1", "Everything"));
    shell.state.failNext.set(
      "core_query:list_projects",
      refuse({ kind: "storage", message: "storage: the index is rebuilding" }),
    );
    await renderApp("/");
    await expect
      .element(page.getByText("The views are not available until the projects are loaded."))
      .toBeInTheDocument();
    expect(page.getByText("No saved views yet").elements()).toEqual([]);
  });
});

describe("managing a view from the sidebar", () => {
  async function actions(name: string) {
    await viewLink(name).hover();
    await page.getByRole("button", { name: `Actions for ${name}` }).click();
  }

  it("renames it with RenameView", async () => {
    const shell = seed();
    shell.state.views.push(openWork());
    await renderApp("/");
    await actions("Open work");
    await page.getByRole("menuitem", { name: "Rename…" }).click();
    const name = dialog().getByRole("textbox", { name: "Name" });
    await expect.element(name).toHaveValue("Open work");
    await name.fill("In progress");
    await dialog().getByRole("button", { name: "Rename" }).click();
    await expect.element(viewLink("In progress")).toBeInTheDocument();
    expect(sent(shell, "rename_view")).toEqual([
      { type: "rename_view", id: "v1", name: "In progress" },
    ]);
  });

  it("moves it down and up with ReorderView, between the views that become its neighbours", async () => {
    const shell = seed();
    shell.state.views.push(
      savedView("v1", "One", { rank: "10" }),
      savedView("v2", "Two", { rank: "20" }),
      savedView("v3", "Three", { rank: "30" }),
    );
    await renderApp("/");
    const order = () =>
      [...sidebar().querySelectorAll("section[aria-label^='Views of'] [data-sidebar=menu-button]")].map(
        (button) => button.textContent?.trim(),
      );
    await expect.element(viewLink("Three")).toBeInTheDocument();

    await actions("One");
    await page.getByRole("menuitem", { name: "Move down" }).click();
    await expect.poll(order).toEqual(["Two", "One", "Three"]);
    expect(sent(shell, "reorder_view")).toEqual([
      { type: "reorder_view", id: "v1", between: ["v2", "v3"] },
    ]);

    await actions("Three");
    await page.getByRole("menuitem", { name: "Move up" }).click();
    await expect.poll(order).toEqual(["Two", "Three", "One"]);
    expect(sent(shell, "reorder_view")[1]).toEqual({
      type: "reorder_view",
      id: "v3",
      between: ["v2", "v1"],
    });

    await actions("Two");
    await expect.element(page.getByRole("menuitem", { name: "Move up" })).toHaveAttribute("aria-disabled", "true");
  });

  it("does not say that a view was not moved when that cannot be told", async () => {
    const shell = seed();
    shell.state.views.push(savedView("v1", "One", { rank: "10" }), savedView("v2", "Two", { rank: "20" }));
    await renderApp("/");
    shell.state.writeFails.set("core_execute:reorder_view", "unknown");
    await actions("One");
    await page.getByRole("menuitem", { name: "Move down" }).click();
    await expect
      .element(page.getByText("It is not known whether the change was made", { exact: true }))
      .toBeInTheDocument();
    expect(page.getByText("One was not moved", { exact: true }).elements()).toHaveLength(0);
  });

  it("deletes it with DeleteView, and restores it from the toast with RestoreView", async () => {
    const shell = seed();
    shell.state.views.push(openWork());
    await renderApp("/");
    await actions("Open work");
    await page.getByRole("menuitem", { name: "Delete view" }).click();
    await expect.element(page.getByText("Deleted Open work", { exact: true })).toBeInTheDocument();
    await expect.element(viewLink("Open work")).not.toBeInTheDocument();
    expect(sent(shell, "delete_view")).toEqual([{ type: "delete_view", id: "v1" }]);

    await page.getByRole("button", { name: "Undo", exact: true }).click();
    await expect.element(viewLink("Open work")).toBeInTheDocument();
    expect(sent(shell, "restore_view")).toEqual([{ type: "restore_view", id: "v1" }]);
  });

  it("is off in a read-only workspace", async () => {
    const shell = installMockCore({ readOnly: true });
    shell.state.projects.push(node("p1", "project", "KEEL", "Keel"));
    shell.state.views.push(openWork());
    await renderApp("/");
    await actions("Open work");
    await expect.element(page.getByRole("menuitem", { name: "Delete view" })).toHaveAttribute("aria-disabled", "true");
    await expect.element(page.getByRole("menuitem", { name: "Rename…" })).toHaveAttribute("aria-disabled", "true");
  });
});

describe("a view that was deleted", () => {
  it("says so when a URL names it, and Restore view sends RestoreView and brings it back", async () => {
    const shell = seed();
    shell.state.views.push(openWork({ tombstone: { deleted_at: 0, deleted_by: "u1" } }));
    const { router } = await renderApp("/projects/p1/list?view=v1");
    await expect
      .element(strip().getByText("This view was deleted.", { exact: true }))
      .toBeInTheDocument();
    expect(router.state.location.search).not.toHaveProperty("group");
    expect(readLastView("p1")).toBeNull();

    await strip().getByRole("button", { name: "Restore view" }).click();
    expect(sent(shell, "restore_view")).toEqual([{ type: "restore_view", id: "v1" }]);
    await expect.element(page.getByText("This view was deleted.")).not.toBeInTheDocument();
    await expect.poll(() => router.state.location.search).toMatchObject({ group: "priority" });
    await expect.element(viewLink("Open work")).toBeInTheDocument();
  });

  it("is listed in the trash with a Restore action that sends RestoreView", async () => {
    const shell = seed();
    shell.state.views.push(
      openWork({ tombstone: { deleted_at: 0, deleted_by: "u1" } }),
      savedView("v2", "Everything", { tombstone: { deleted_at: 0, deleted_by: "u1" } }),
    );
    await renderApp("/trash");
    await expect.element(page.getByRole("button", { name: "Restore Open work" })).toBeInTheDocument();
    const table = page.getByRole("table", { name: "Deleted views" });
    await expect.element(table.getByText("Keel", { exact: true })).toBeInTheDocument();
    await expect.element(table.getByText("Workspace", { exact: true })).toBeInTheDocument();

    await page.getByRole("button", { name: "Restore Open work" }).click();
    expect(sent(shell, "restore_view")).toEqual([{ type: "restore_view", id: "v1" }]);
    await expect
      .element(page.getByRole("button", { name: "Restore Open work" }))
      .not.toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Restore Everything" })).toBeInTheDocument();
  });

  it("cannot be restored from the page that names it in a read-only workspace", async () => {
    const shell = seed({ readOnly: true });
    shell.state.views.push(openWork({ tombstone: { deleted_at: 0, deleted_by: "u1" } }));
    await renderApp("/projects/p1/list?view=v1");
    const restore = strip().getByRole("button", { name: "Restore view" });
    await expect.element(restore).toBeInTheDocument();
    await expect.element(restore).toBeDisabled();
    await restore.click({ force: true });
    expect(shell.callsOf("core_execute")).toEqual([]);
  });

  it("cannot be restored from the trash in a read-only workspace", async () => {
    const shell = seed({ readOnly: true });
    shell.state.views.push(openWork({ tombstone: { deleted_at: 0, deleted_by: "u1" } }));
    await renderApp("/trash");
    const restore = page.getByRole("button", { name: "Restore Open work" });
    await expect.element(restore).toBeInTheDocument();
    await expect.element(restore).toBeDisabled();
    await restore.click({ force: true });
    expect(shell.callsOf("core_execute")).toEqual([]);
  });

  it("says no view was deleted when none was, and shows the failure of reading them", async () => {
    const shell = seed();
    await renderApp("/trash");
    await expect.element(page.getByText("Nothing deleted", { exact: true })).toBeInTheDocument();
    await cleanup();

    // Every read of views fails, the sidebar's and the trash's alike.
    const unreadable = refuse({ kind: "storage", message: "storage: the views are not readable" });
    const fail = () => {
      shell.state.failNext.set("core_query:list_views", fail);
      return unreadable();
    };
    shell.state.failNext.set("core_query:list_views", fail);
    await renderApp("/trash");
    await expect
      .element(page.getByText("The deleted views could not be loaded", { exact: true }))
      .toBeInTheDocument();
    expect(page.getByText("Nothing deleted", { exact: true }).elements()).toEqual([]);
  });
});

describe("the last view open in a project", () => {
  it("is remembered on this device, and the start page returns to it", async () => {
    const shell = seed();
    shell.state.views.push(openWork());
    await renderApp("/projects/p1/list?view=v1");
    await expect.element(strip().getByText("Open work", { exact: true })).toBeInTheDocument();
    expect(readLastView("p1")).toBe("v1");
    await cleanup();

    storeLastOpen({ projectId: "p1", view: "list" });
    const { router } = await renderApp("/");
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p1/list");
    expect(router.state.location.search).toMatchObject({ view: "v1" });
    await expect.element(strip().getByText("Open work", { exact: true })).toBeInTheDocument();
  });

  it("is forgotten once the project is shown without a view", async () => {
    const shell = seed();
    shell.state.views.push(openWork());
    storeLastView("p1", "v1");
    await renderApp("/projects/p1/list");
    await expect.element(viewLink("Open work")).toBeInTheDocument();
    await expect.poll(() => readLastView("p1")).toBeNull();
  });
});
