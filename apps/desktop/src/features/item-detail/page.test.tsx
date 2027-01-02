// The page of an item and the ways to and from it, through the whole app: the stylesheet places the
// rail, so the tests run in the window sizes the guide names.
import { createHashHistory, createMemoryHistory, type RouterHistory } from "@tanstack/react-router";
import { emit } from "@tauri-apps/api/event";
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import App from "@/App";
import { toLocalDate } from "@/features/items/editors/date";
import { dependency } from "./dependencies/test-seed";
import { renderApp } from "@/features/shell/render-app";
import type { Command_Serialize } from "@/lib/bindings.gen";
import { createAppRouter } from "@/routes/router";
import { installMatchMedia } from "@/test/match-media";
import { field, installMockCore, node, refuse, savedView, workflow } from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";

type Shell = ReturnType<typeof installMockCore>;

const TODO = "s-todo";

/**
 * The projects `p1` (KEEL) and `p2` (WEB); in `p1` the epic `e1`, under it the task `t1` with the
 * subtask `s1`, and the task `t2`, which `t1` depends on.
 */
function seed(options: { readOnly?: boolean } = {}): Shell {
  const shell = installMockCore(options);
  for (const [id, key, title] of [
    ["p1", "KEEL", "Keel"],
    ["p2", "WEB", "Website"],
  ] as const) {
    const project = node(id, "project", key, title);
    project.workflow = "w1";
    shell.state.projects.push(project);
  }
  shell.state.workflows.push(
    workflow("w1", [{ id: TODO, name: "To do", category: "todo", color: "#6b7280" }]),
  );
  const add = (id: string, kind: "epic" | "task" | "subtask", number: number, title: string, parent?: string) => {
    const item = node(id, kind, `KEEL-${number}`, title);
    item.status = TODO;
    item.rank = String(number);
    shell.state.items.push(item);
    shell.state.itemProjects.set(id, "p1");
    if (parent) shell.state.parents.set(id, parent);
    return item;
  };
  add("e1", "epic", 1, "First release");
  add("t1", "task", 2, "Write the docs", "e1").due_date = toLocalDate(new Date());
  add("s1", "subtask", 3, "Collect the pages", "t1");
  add("t2", "task", 4, "Choose the tool", "e1");
  shell.state.dependencies.push(dependency("d1", "t2", "t1"));
  return shell;
}

beforeEach(async () => {
  await page.viewport(1280, 800);
  installMatchMedia(false);
  window.localStorage.clear();
});

afterEach(async () => {
  vi.useRealTimers();
  await cleanup();
  clearMocks();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  window.localStorage.clear();
});

const PAGE = "/projects/p1/items/t1";

const slot = (name: string) => document.querySelector<HTMLElement>(`[data-slot=${name}]`);
const popup = () => slot("drawer-popup");
const itemPage = () => slot("item-page");
const rail = () => slot("item-page-rail") as HTMLElement;
const region = (name: string) => page.getByRole("region", { name, exact: true });
const title = () => page.getByRole("textbox", { name: "Title" });
const openButton = () => page.getByRole("button", { name: "Open as page" });
const rowTitle = (name: string) => page.getByRole("button", { name, exact: true });
const altEnter = () => userEvent.keyboard("{Alt>}{Enter}{/Alt}");
const ctrlK = () => userEvent.keyboard("{Control>}k{/Control}");
const shiftEnter = () => userEvent.keyboard("{Shift>}{Enter}{/Shift}");
const paletteInput = () => page.getByRole("combobox", { name: "Search items or run a command" });
const shortcutsDialog = () => page.getByRole("dialog", { name: "Keyboard shortcuts" });
const newItemDialog = () => page.getByRole("dialog", { name: "New item" });
const itemPanel = () => page.getByRole("dialog", { name: "Item details" });
const commandsOf = (shell: Shell, type: string) =>
  shell
    .callsOf(`core_execute:${type}`)
    .map((call) => (call.payload as { command: Command_Serialize }).command);
/** Where the focus is, once the page has it. */
const pageHasFocus = (name: string) =>
  expect.poll(() => document.activeElement === region(name).query()).toBe(true);
const pause = () => new Promise((resolve) => setTimeout(resolve, 150));

/** Types into the description with no typing pause ending between two keys, and none left running. */
async function typeAtOnce(text: string) {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  await userEvent.keyboard(text);
  vi.useRealTimers();
}

describe("the page of an item", () => {
  it("shows the path in the header bar, the panel's content and the properties as rows", async () => {
    const shell = seed();
    const definition = field("f1", "Component", "text");
    shell.state.fields.push(definition);
    await renderApp(PAGE);
    await expect.element(title()).toHaveValue("Write the docs");
    expect(popup()).toBeNull();

    const bar = slot("header-bar") as HTMLElement;
    await expect.poll(() => bar.textContent).toContain("My workspaceKeelFirst releaseKEEL-2");
    await expect.element(page.getByRole("button", { name: "Parent options" })).toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Item actions" })).toBeInTheDocument();
    await expect.element(page.getByRole("heading", { level: 1, name: "KEEL-2 Write the docs" })).toBeInTheDocument();

    for (const name of ["Description", "Sub-items", "Dependencies", "Attachments"]) {
      await expect.element(page.getByRole("heading", { name, exact: true })).toBeInTheDocument();
    }
    await expect.element(page.getByRole("tab", { name: "History" })).toBeInTheDocument();
    // The custom fields are in the rail, not in a section of the content.
    await expect.element(page.getByRole("heading", { name: "Fields" })).not.toBeInTheDocument();
    await expect.poll(() => [...rail().querySelectorAll("dt")].map((label) => label.textContent)).toEqual([
      "Status",
      "Priority",
      "Assignees",
      "Start date",
      "Due date",
      "Component",
    ]);
    await expect.element(page.getByRole("combobox", { name: "Status" })).toHaveTextContent("To do");
    expect(rail().querySelector("[data-slot=item-detail-stamps]")).not.toBeNull();
    // "Fill in" of a missing required field finds its row by this.
    expect(rail().querySelector("[data-field=f1]")).not.toBeNull();
  });

  it("edits a property from its row, and shows a refusal under the row", async () => {
    const shell = seed();
    await renderApp(PAGE);
    await page.getByRole("combobox", { name: "Priority" }).click();
    await page.getByRole("option", { name: "High", exact: true }).click();
    await expect.element(page.getByRole("combobox", { name: "Priority" })).toHaveTextContent("High");
    expect(commandsOf(shell, "update_item")).toEqual([
      { type: "update_item", id: "t1", priority: { type: "set", value: "high" } },
    ]);

    shell.state.failNext.set("core_execute:update_item", refuse({ kind: "validation", message: "no such priority" }));
    await page.getByRole("combobox", { name: "Priority" }).click();
    await page.getByRole("option", { name: "Low", exact: true }).click();
    await expect.element(page.getByRole("alert")).toHaveTextContent("no such priority");
    await expect.element(page.getByRole("combobox", { name: "Priority" })).toHaveAttribute("aria-invalid", "true");
  });

  it("has the same parent menu as the panel's breadcrumb", async () => {
    const shell = seed();
    await renderApp(PAGE);
    await page.getByRole("button", { name: "Parent options" }).click();
    await expect.element(page.getByRole("menuitem", { name: "Change parent…" })).toBeInTheDocument();
    await page.getByRole("menuitem", { name: "Move to the top of Keel" }).click();
    await expect.poll(() => commandsOf(shell, "move_item")).toEqual([
      { type: "move_item", id: "t1", new_parent: "p1", place: { type: "last" } },
    ]);
  });

  it("has the column beside a rail of 256 px from 1280 px, and the rows under the title below it", async () => {
    seed();
    await renderApp(PAGE);
    await expect.element(title()).toHaveValue("Write the docs");
    const content = slot("item-page-content") as HTMLElement;
    const head = slot("item-page-head") as HTMLElement;
    const box = (element: Element) => element.getBoundingClientRect();

    expect(box(rail()).width).toBe(256);
    expect(box(rail()).left).toBeGreaterThanOrEqual(box(content).right);
    const padding = Number.parseFloat(getComputedStyle(content).paddingLeft) * 2;
    expect(box(content).width - padding).toBeLessThanOrEqual(720);
    expect(box(content).top).toBeLessThan(box(rail()).bottom);

    for (const width of [1279, 1024, 800]) {
      await page.viewport(width, 800);
      await expect.poll(() => box(rail()).top >= box(head).bottom).toBe(true);
      expect(box(content).top).toBeGreaterThanOrEqual(box(rail()).bottom);
      expect(box(content).width - padding).toBeLessThanOrEqual(720);
      const scroller = head.closest("[role=region]") as HTMLElement;
      expect(scroller.scrollWidth).toBeLessThanOrEqual(scroller.clientWidth);
      expect(document.documentElement.scrollWidth).toBeLessThanOrEqual(window.innerWidth);
    }
  });

  it("stays a page when a sub-item, a dependency or a parent is opened, and Back steps through them", async () => {
    seed();
    const { router } = await renderApp("/projects/p1/list");
    await rowTitle("Write the docs").click();
    await openButton().click();
    await pageHasFocus("KEEL-2 Write the docs");

    await expect.poll(popup).toBeNull();
    await page.getByRole("button", { name: "Subtask KEEL-3 Collect the pages" }).click();
    await expect.element(title()).toHaveValue("Collect the pages");
    expect(router.state.location.pathname).toBe("/projects/p1/items/s1");
    expect(popup()).toBeNull();
    await pageHasFocus("KEEL-3 Collect the pages");

    await page.getByRole("button", { name: "Write the docs", exact: true }).click();
    await expect.element(title()).toHaveValue("Write the docs");
    expect(router.state.location.pathname).toBe(PAGE);

    const dependency = () => slot("item-dependencies")?.querySelector<HTMLElement>("[data-slot=dependency-open]") ?? null;
    await expect.poll(dependency).not.toBeNull();
    dependency()!.click();
    await expect.element(title()).toHaveValue("Choose the tool");
    expect(router.state.location.pathname).toBe("/projects/p1/items/t2");
    expect(popup()).toBeNull();

    for (const path of [PAGE, "/projects/p1/items/s1", PAGE, "/projects/p1/list"]) {
      router.history.back();
      await expect.poll(() => router.state.location.pathname).toBe(path);
    }
    expect(router.state.location.search).toEqual({});
  });

  it("leads back to the project through the breadcrumb when it was opened by its address", async () => {
    seed();
    const { router } = await renderApp(PAGE);
    const crumb = () => slot("header-bar")?.querySelector<HTMLElement>("button[title=Keel]") ?? null;
    await expect.poll(crumb).not.toBeNull();
    crumb()!.click();
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p1/list");
  });

  it("sends a title and a description being typed when the window's history leaves it", async () => {
    const shell = seed();
    const { router } = await renderApp("/projects/p1/list");
    await rowTitle("Write the docs").click();
    await openButton().click();
    await pageHasFocus("KEEL-2 Write the docs");

    await title().fill("Write better docs");
    router.history.back();
    await expect.poll(() => commandsOf(shell, "update_item")).toEqual([
      { type: "update_item", id: "t1", title: "Write better docs" },
    ]);

    router.history.forward();
    await expect.element(title()).toHaveValue("Write better docs");
    await page.getByRole("button", { name: "Edit description" }).click();
    await typeAtOnce("All pages");
    router.history.back();
    await expect.poll(() => commandsOf(shell, "set_description")).toEqual([
      { type: "set_description", id: "t1", text: "All pages" },
    ]);
  });

  it("leaves for the project's last view once the item is deleted, and Undo brings it back", async () => {
    const shell = seed();
    const { router } = await renderApp("/projects/p1/board");
    await expect.element(page.getByTestId("board")).toBeInTheDocument();
    await router.navigate({ to: "/projects/$projectId/items/$itemId", params: { projectId: "p1", itemId: "t2" } });
    await page.getByRole("button", { name: "Item actions" }).click();
    await page.getByRole("menuitem", { name: "Delete…" }).click();
    await page.getByRole("button", { name: "Delete item" }).click();
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p1/board");
    expect(itemPage()).toBeNull();
    await page.getByRole("button", { name: "Undo" }).click();
    await expect.poll(() => commandsOf(shell, "restore_item")).toEqual([{ type: "restore_item", id: "t2" }]);
  });

  it("attaches the files dropped on it", async () => {
    const shell = seed();
    await renderApp(PAGE);
    await expect.element(page.getByRole("heading", { name: "Attachments" })).toBeInTheDocument();
    const box = itemPage()!.getBoundingClientRect();
    const position = {
      x: (box.left + box.width / 2) * window.devicePixelRatio,
      y: (box.top + box.height / 2) * window.devicePixelRatio,
    };
    await expect
      .poll(async () => {
        await emit("tauri://drag-enter", { paths: ["D:\\plan.pdf"], position });
        return slot("attachment-drop")?.textContent;
      })
      .toBe("Drop files to attach");
    await emit("tauri://drag-drop", { paths: ["D:\\plan.pdf"], position });
    await expect.poll(() => shell.calls.filter((call) => call.command === "attachment_add").length).toBe(1);
  });

  it("leaves the anchors of its fields to a panel that is open over it", async () => {
    const shell = seed();
    shell.state.fields.push(field("f1", "Component", "text"));
    await renderApp(`${PAGE}?item=t2`);
    await expect.poll(() => popup()?.querySelectorAll("[data-field=f1]").length).toBe(1);
    await expect.poll(() => rail().querySelectorAll("[data-slot=property-row]").length).toBe(6);
    expect(document.querySelectorAll("[data-field=f1]")).toHaveLength(1);
  });
});

describe("the states of the page", () => {
  const notFound = async () => {
    await expect.element(page.getByText("Item not found", { exact: true })).toBeInTheDocument();
    // The header bar still leads to the project.
    await expect.element(page.getByRole("link", { name: "Keel", exact: true }).first()).toBeInTheDocument();
  };

  it("shows a skeleton while the item loads", async () => {
    const shell = seed();
    let release: () => void = () => {};
    shell.state.gates.set("core_query:get_item", new Promise<void>((resolve) => (release = resolve)));
    await renderApp(PAGE);
    await expect.element(page.getByRole("status", { name: "Loading item" })).toBeInTheDocument();
    release();
    await expect.element(title()).toHaveValue("Write the docs");
  });

  it("says an item that does not exist, is deleted or is of another project is not found", async () => {
    const shell = seed();
    shell.state.items.find((item) => item.id === "t2")!.tombstone = { deleted_at: 1, deleted_by: "u1" };
    const { router } = await renderApp("/projects/p1/items/nothing");
    await notFound();
    await router.navigate({ to: "/projects/$projectId/items/$itemId", params: { projectId: "p1", itemId: "t2" } });
    await notFound();
    await router.navigate({ to: "/projects/$projectId/items/$itemId", params: { projectId: "p2", itemId: "t1" } });
    await expect.element(page.getByText("Item not found", { exact: true })).toBeInTheDocument();
    await expect.element(title()).not.toBeInTheDocument();
  });

  it("says an address that holds no ID names no item", async () => {
    const shell = seed();
    shell.state.failNext.set("core_query:get_item", () => {
      throw "invalid args `query` for command `core_query`";
    });
    await renderApp("/projects/p1/items/nothing");
    await notFound();
    await expect.element(page.getByRole("button", { name: "Try again" })).not.toBeInTheDocument();
  });

  it("shows a failed read with a retry", async () => {
    const shell = seed();
    shell.state.failNext.set("core_query:get_item", refuse({ kind: "storage", message: "the disk is gone" }));
    await renderApp(PAGE);
    await expect.element(page.getByText("The item could not be loaded")).toBeInTheDocument();
    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(title()).toHaveValue("Write the docs");
  });

  it("disables the editors in a read-only workspace", async () => {
    seed({ readOnly: true });
    await renderApp(PAGE);
    await expect.element(title()).toHaveAttribute("readonly");
    for (const name of ["Status", "Priority"]) {
      await expect.element(page.getByRole("combobox", { name })).toBeDisabled();
    }
    for (const name of [/^Assignees/, /^Start date/, /^Due date/]) {
      await expect.element(page.getByRole("button", { name })).toBeDisabled();
    }
  });
});

describe("the panel's way to the page", () => {
  it("has the button between the item actions and close, with the shortcut in its tooltip", async () => {
    seed();
    await renderApp("/projects/p1/list?item=t1");
    await expect.element(openButton()).toBeInTheDocument();
    const names = [...slot("item-panel-bar")!.querySelectorAll("button[aria-label]")].map((button) =>
      button.getAttribute("aria-label"),
    );
    expect(names.slice(-3)).toEqual(["Item actions", "Open as page", "Close"]);
    await openButton().hover();
    await expect.poll(() => slot("tooltip-popup")?.textContent).toBe("Open as page AltEnter");
  });

  it("opens the page from the button, and Back returns to the list with the panel closed and the focus on the row", async () => {
    seed();
    const { router } = await renderApp("/projects/p1/list");
    await rowTitle("Write the docs").click();
    await openButton().click();
    await expect.poll(() => router.state.location.pathname).toBe(PAGE);
    expect(router.state.location.search).toEqual({});
    await pageHasFocus("KEEL-2 Write the docs");
    // The focus stays on the page once the panel is gone.
    await expect.poll(popup).toBeNull();
    await pageHasFocus("KEEL-2 Write the docs");

    router.history.back();
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p1/list");
    expect(router.state.location.search).toEqual({});
    await expect.poll(() => document.activeElement?.textContent).toBe("Write the docs");
    expect(popup()).toBeNull();
    // The panel's entry is gone: one step back from the page was the view, with nothing before it.
    expect(router.history.location.state.__TSR_index).toBe(0);
  });

  it("opens the page with Alt and Enter from the title, and sends what was typed there", async () => {
    const shell = seed();
    const { router } = await renderApp("/projects/p1/list");
    await rowTitle("Write the docs").click();
    await title().fill("Write better docs");
    await altEnter();
    await expect.poll(() => router.state.location.pathname).toBe(PAGE);
    await expect.element(title()).toHaveValue("Write better docs");
    expect(commandsOf(shell, "update_item")).toEqual([
      { type: "update_item", id: "t1", title: "Write better docs" },
    ]);
  });

  it("opens the page with Alt and Enter after a field was left with Enter", async () => {
    seed();
    const { router } = await renderApp("/projects/p1/list?item=t1");
    await title().click();
    await userEvent.keyboard("{Enter}");
    await altEnter();
    await expect.poll(() => router.state.location.pathname).toBe(PAGE);
  });

  it("opens the page with Alt and Enter from the description, and saves it without a line break", async () => {
    // The mock keeps no description, so what was saved is what the command carries.
    const shell = seed();
    const { router } = await renderApp("/projects/p1/list?item=t1");
    await page.getByRole("button", { name: "Edit description" }).click();
    await typeAtOnce("All pages");
    await altEnter();
    await expect.poll(() => router.state.location.pathname).toBe(PAGE);
    await expect.poll(() => commandsOf(shell, "set_description")).toEqual([
      { type: "set_description", id: "t1", text: "All pages" },
    ]);
  });

  it("opens no page from a menu or a list above the panel", async () => {
    seed();
    const { router } = await renderApp("/projects/p1/list?item=t1");
    await page.getByRole("button", { name: "Item actions" }).click();
    await expect.element(page.getByRole("menuitem", { name: "Move to…" })).toBeInTheDocument();
    // At once, while the focus may still be on the menu's button, and again once it is in the menu.
    await altEnter();
    await expect.poll(() => document.activeElement?.closest("[data-slot=menu-popup]") !== null).toBe(true);
    await altEnter();
    await userEvent.keyboard("{Escape}");
    await page.getByRole("combobox", { name: "Status" }).click();
    await expect.element(page.getByRole("option", { name: "To do" })).toBeInTheDocument();
    await altEnter();
    await pause();
    expect(router.state.location.pathname).toBe("/projects/p1/list");
  });

  for (const [view, path] of [
    ["board", "/projects/p1/board"],
    ["calendar", "/projects/p1/calendar"],
    ["Gantt chart", "/projects/p1/gantt"],
    ["saved view", "/projects/p1/list?view=v1"],
  ] as const) {
    it(`returns from the page to the ${view} it was opened from, on the item`, async () => {
      const shell = seed();
      shell.state.views.push(savedView("v1", "Open items", { kind: "list" }));
      const { router } = await renderApp(path);
      const before = router.state.location.pathname;
      const beforeSearch = router.state.location.search;
      await router.navigate({ to: ".", search: (previous: object) => ({ ...previous, item: "t1" }) });
      await openButton().click();
      await pageHasFocus("KEEL-2 Write the docs");
      router.history.back();
      await expect.poll(() => router.state.location.pathname).toBe(before);
      expect(router.state.location.search).toEqual(beforeSearch);
      await expect.poll(popup).toBeNull();
      await expect
        .poll(() => document.activeElement?.closest("[data-item-id], [data-task-id]")?.outerHTML ?? "", {
          timeout: 5000,
        })
        .toContain("Write the docs");

      // Nothing of the page stays behind: a dialog closing over the view returns to the item.
      const item = document.activeElement;
      await ctrlK();
      await expect.element(paletteInput()).toHaveFocus();
      await userEvent.keyboard("{Escape}");
      await expect.element(paletteInput()).not.toBeInTheDocument();
      await userEvent.keyboard("?");
      await reachedByEsc(shortcutsDialog);
      await userEvent.keyboard("{Escape}");
      await expect.element(shortcutsDialog()).not.toBeInTheDocument();
      await pause();
      expect(document.activeElement).toBe(item);
    });
  }

  it("returns the focus within the panel after the palette and the shortcuts dialog, as on any view", async () => {
    seed();
    await renderApp("/projects/p1/list?item=t1");
    await page.getByRole("button", { name: "Item actions" }).click();
    await reachedByEsc(() => page.getByRole("menu"));
    await userEvent.keyboard("{Escape}");
    const actions = page.getByRole("button", { name: "Item actions" });
    await expect.element(actions).toHaveFocus();

    await ctrlK();
    await expect.element(paletteInput()).toHaveFocus();
    await userEvent.keyboard("{Escape}");
    await expect.element(paletteInput()).not.toBeInTheDocument();
    await expect.element(actions).toHaveFocus();

    // The panel keeps `?` for itself, so the dialog is opened over it from the palette.
    await ctrlK();
    await paletteInput().fill("keyboard");
    await userEvent.keyboard("{Enter}");
    // A dialog closed while the palette is still fading out gives the focus to the field that then goes.
    await expect.poll(() => slot("command-dialog-popup")).toBeNull();
    await reachedByEsc(shortcutsDialog);
    await userEvent.keyboard("{Escape}");
    await expect.element(shortcutsDialog()).not.toBeInTheDocument();
    await pause();
    await expect.element(actions).toHaveFocus();
  });

  it("returns from the page to the search result it was opened from", async () => {
    seed();
    const { router } = await renderApp("/search?q=docs");
    await rowTitle("Write the docs").click();
    await openButton().click();
    await pageHasFocus("KEEL-2 Write the docs");
    router.history.back();
    await expect.poll(() => router.state.location.pathname).toBe("/search");
    expect(router.state.location.search).toMatchObject({ q: "docs" });
    await expect.poll(() => document.activeElement?.textContent).toBe("Write the docs");
  });

  it("stays in the search field that is clicked before the results of the way back are read", async () => {
    const shell = seed();
    // Opened by its address, with the search behind it: its results are not read yet.
    const history = createMemoryHistory({ initialEntries: ["/search?q=docs", PAGE], initialIndex: 1 });
    await renderWithCore(<App router={createAppRouter(history)} />);
    await expect.element(title()).toHaveValue("Write the docs");
    let release: () => void = () => {};
    shell.state.gates.set("core_query:search", new Promise<void>((resolve) => (release = resolve)));

    history.back();
    const search = page.getByRole("searchbox", { name: "Search items" });
    await expect.element(search).toHaveFocus();
    await search.click();
    release();
    await expect.element(rowTitle("Write the docs")).toBeInTheDocument();
    await pause();
    await expect.element(search).toHaveFocus();
  });
});

// The window of the app keeps its history in the hash: it writes an entry late and pops one later.
describe("the way to the page and back on the window's own history", () => {
  let history: RouterHistory | undefined;
  // The test page's own address: the history reads its query into every address, and the app has none.
  let address = "";

  beforeEach(() => {
    address = window.location.href;
  });

  afterEach(async () => {
    await cleanup();
    history?.destroy();
    window.history.replaceState(null, "", address);
  });

  async function renderAt(path: string) {
    window.history.replaceState(null, "", `${window.location.pathname}#${path}`);
    history = createHashHistory();
    const router = createAppRouter(history);
    await renderWithCore(<App router={router} />);
    return router;
  }

  async function openAndGoBack(router: ReturnType<typeof createAppRouter>) {
    await openButton().click();
    await expect.poll(() => window.location.hash).toBe(`#${PAGE}`);
    await pageHasFocus("KEEL-2 Write the docs");
    window.history.back();
    await expect.poll(() => window.location.hash).toBe("#/projects/p1/list");
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p1/list");
    expect(router.state.location.search).toEqual({});
    await expect.poll(popup).toBeNull();
  }

  it("goes back to the view that the panel was opened over", async () => {
    seed();
    const router = await renderAt("/projects/p1/list");
    await rowTitle("Write the docs").click();
    await expect.element(title()).toHaveValue("Write the docs");
    await openAndGoBack(router);
    expect(router.history.location.state.__TSR_index).toBe(0);
  });

  it("goes back one view, not two, when the button is pressed twice at once", async () => {
    seed();
    // An entry before the view, which a second step back would reach.
    const router = await renderAt("/activity");
    await router.navigate({ to: "/projects/$projectId/list", params: { projectId: "p1" } });
    await rowTitle("Write the docs").click();
    await expect.element(title()).toHaveValue("Write the docs");
    const button = openButton().element() as HTMLElement;
    button.click();
    button.click();
    await expect.poll(() => window.location.hash).toBe(`#${PAGE}`);
    await pause();
    expect(window.location.hash).toBe(`#${PAGE}`);
    expect(router.history.location.state.__TSR_index).toBe(2);
  });

  it("takes the panel out of the entry when the view without it is not known", async () => {
    seed();
    const router = await renderAt("/projects/p1/list?item=t1");
    await openAndGoBack(router);
  });
});

/** Highlights KEEL-2 in the palette. */
async function search(text: string) {
  await ctrlK();
  await paletteInput().fill(text);
  await expect.element(page.getByRole("option", { name: /KEEL-2/ })).toHaveAttribute("data-highlighted");
}

describe("the palette's way to the page", () => {
  it("opens the highlighted item's page with Shift and Enter, and Back returns to where it was", async () => {
    seed();
    const { router } = await renderApp("/projects/p1/board");
    await expect.element(page.getByTestId("board")).toBeInTheDocument();
    await search("KEEL-2");
    await shiftEnter();
    await expect.poll(() => router.state.location.pathname).toBe(PAGE);
    expect(router.state.location.search).toEqual({});
    await pageHasFocus("KEEL-2 Write the docs");
    await expect.element(paletteInput()).not.toBeInTheDocument();
    router.history.back();
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p1/board");
  });

  it("opens the panel with Enter alone", async () => {
    seed();
    const { router } = await renderApp("/projects/p1/board");
    await expect.element(page.getByTestId("board")).toBeInTheDocument();
    await search("KEEL-2");
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => router.state.location.search).toEqual({ item: "t1" });
    expect(router.state.location.pathname).toBe("/projects/p1/board");
  });

  it("leaves a panel that was open out of the way back", async () => {
    seed();
    const { router } = await renderApp("/projects/p1/list");
    await rowTitle("Choose the tool").click();
    await expect.element(title()).toHaveValue("Choose the tool");
    await search("KEEL-2");
    await shiftEnter();
    await expect.poll(() => router.state.location.pathname).toBe(PAGE);
    await expect.poll(popup).toBeNull();
    router.history.back();
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p1/list");
    expect(router.state.location.search).toEqual({});
  });

  it("does nothing with Shift and Enter on a command", async () => {
    seed();
    const { router } = await renderApp("/projects/p1/list");
    await ctrlK();
    await paletteInput().fill("trash");
    await expect.element(page.getByRole("option", { name: "Go to Trash" })).toHaveAttribute("data-highlighted");
    await shiftEnter();
    await pause();
    expect(router.state.location.pathname).toBe("/projects/p1/list");
    await expect.element(paletteInput()).toBeInTheDocument();
  });

  it("lists both shortcuts in the shortcuts dialog", async () => {
    seed();
    await renderApp("/projects/p1/list");
    await expect.element(rowTitle("Write the docs")).toBeInTheDocument();
    await userEvent.keyboard("?");
    const dialog = page.getByRole("dialog", { name: "Keyboard shortcuts" });
    await expect.element(dialog).toBeInTheDocument();
    const entry = (name: string) =>
      [...dialog.element().querySelectorAll("li")].find((item) => item.textContent?.startsWith(name))?.textContent;
    expect(entry("Open the item as a page")).toBe("Open the item as a pageAltEnter");
    expect(entry("Open the chosen item as a page")).toBe("Open the chosen item as a pageShiftEnter");
  });
});

type Overlay = () => ReturnType<typeof page.getByRole>;

/** Esc reaches what is open only once the focus is in it and no tooltip is left to take the key. */
async function reachedByEsc(overlay: Overlay) {
  await expect.element(overlay()).toBeInTheDocument();
  await expect.poll(() => overlay().element().contains(document.activeElement)).toBe(true);
  await expect.poll(() => slot("tooltip-popup")).toBeNull();
}

describe("the focus when the panel closes over a view", () => {
  const panel = () => page.getByRole("dialog", { name: "Item details" });

  async function openPanel() {
    seed();
    await renderApp("/projects/p1/list");
    await rowTitle("Write the docs").click();
    await reachedByEsc(panel);
  }

  it("is back on the row that the panel was opened from", async () => {
    await openPanel();
    await userEvent.keyboard("{Escape}");
    await expect.poll(popup).toBeNull();
    await expect.element(rowTitle("Write the docs")).toHaveFocus();
  });

  it("stays in the palette that is opened while the panel closes, with all that is typed", async () => {
    await openPanel();
    // A panel that is still on its way in has no way out to go.
    await expect.poll(() => popup()!.getAnimations().length).toBe(0);
    // A slower way out, so that the palette is open and typed into before the panel is gone.
    const slower = document.createElement("style");
    slower.textContent = "[data-slot=drawer-popup] { transition-duration: 2s !important; }";
    document.head.append(slower);
    try {
      await userEvent.keyboard("{Escape}");
      await ctrlK();
      await expect.element(paletteInput()).toHaveFocus();
      await userEvent.keyboard("cho");
      expect(popup()).not.toBeNull();
      await expect.poll(popup, { timeout: 5000 }).toBeNull();
      await pause();
      await userEvent.keyboard("ose");
      await expect.element(paletteInput()).toHaveFocus();
      await expect.element(paletteInput()).toHaveValue("choose");
    } finally {
      slower.remove();
    }
  });
});

describe("the focus on the page", () => {
  const NAME = "KEEL-2 Write the docs";
  const button = (name: string | RegExp) => page.getByRole("button", { name });

  async function openPage(shell = seed()) {
    const rendered = await renderApp("/projects/p1/list");
    await rowTitle("Write the docs").click();
    await openButton().click();
    await pageHasFocus(NAME);
    await expect.poll(popup).toBeNull();
    return { shell, ...rendered };
  }

  async function runCommand(text: string, option: string) {
    await ctrlK();
    await paletteInput().fill(text);
    await expect.element(page.getByRole("option", { name: option })).toHaveAttribute("data-highlighted");
    await userEvent.keyboard("{Enter}");
  }

  async function closeWithEsc(overlay: Overlay) {
    await reachedByEsc(overlay);
    await userEvent.keyboard("{Escape}");
    await expect.element(overlay()).not.toBeInTheDocument();
  }

  /**
   * A click on the header bar, beside everything that takes the focus: the focus leaves what had it
   * for nowhere, and the page takes it from there.
   */
  async function clickBeside() {
    let leftForNothing = false;
    document.activeElement!.addEventListener(
      "focusout",
      (event) => (leftForNothing = (event as FocusEvent).relatedTarget === null),
      { once: true },
    );
    const bar = slot("header-bar") as HTMLElement;
    await userEvent.click(bar, { position: { x: bar.clientWidth - 200, y: 10 } });
    await expect.poll(() => leftForNothing).toBe(true);
    await pageHasFocus(NAME);
  }

  const pageTitle = () => itemPage()!.querySelector<HTMLInputElement>("input[aria-label=Title]")!;

  /** Types into the title in two goes, with time between them in which the focus could be taken. */
  async function typesIntoTitle(shell: Shell) {
    await title().click();
    await userEvent.keyboard(" notes");
    await pause();
    await pause();
    await userEvent.keyboard(" on c");
    await expect.element(title()).toHaveFocus();
    await expect.element(title()).toHaveValue("Write the docs notes on c");
    expect(commandsOf(shell, "update_item")).toEqual([]);
  }

  /**
   * `c` and `?` are heard as shortcuts, open their dialogs and leave the focus where it was; `g`
   * then `l`, which switches no view on the page, is not typed into anything.
   */
  async function hearsShortcuts(shell: Shell, focused: () => Element | null) {
    await userEvent.keyboard("c");
    await closeWithEsc(newItemDialog);
    await expect.poll(() => document.activeElement === focused()).toBe(true);
    await userEvent.keyboard("?");
    await closeWithEsc(shortcutsDialog);
    await expect.poll(() => document.activeElement === focused()).toBe(true);
    await userEvent.keyboard("gl");
    await expect.element(title()).toHaveValue("Write the docs");
    // Leaving the field that has the focus is what would send something typed into it.
    (document.activeElement as HTMLElement).blur();
    await pause();
    expect(commandsOf(shell, "update_item")).toEqual([]);
  }

  const theRegion = () => region(NAME).query();

  // What is opened, how it is closed, and the control that opened it where there is one.
  const overlays: [name: string, run: () => Promise<void>, opener?: () => Element | null][] = [
    [
      "the palette",
      async () => {
        await ctrlK();
        await closeWithEsc(paletteInput);
      },
    ],
    [
      "the shortcuts dialog",
      async () => {
        await userEvent.keyboard("?");
        await closeWithEsc(shortcutsDialog);
      },
    ],
    [
      "the shortcuts dialog from the palette",
      async () => {
        await runCommand("keyboard", "Keyboard shortcuts ?");
        await closeWithEsc(shortcutsDialog);
      },
    ],
    [
      "the new item dialog",
      async () => {
        await userEvent.keyboard("c");
        await closeWithEsc(newItemDialog);
      },
    ],
    [
      "the new item dialog from the palette",
      async () => {
        await runCommand("new item", "New item C");
        await closeWithEsc(newItemDialog);
      },
    ],
    [
      "the new project dialog from the palette",
      async () => {
        await runCommand("new project", "New project");
        await closeWithEsc(() => page.getByRole("dialog", { name: "New project" }));
      },
    ],
    [
      "the item actions menu",
      async () => {
        await button("Item actions").click();
        await closeWithEsc(() => page.getByRole("menu"));
      },
      () => button("Item actions").query(),
    ],
    [
      "the delete dialog",
      async () => {
        await button("Item actions").click();
        await page.getByRole("menuitem", { name: "Delete…" }).click();
        await button("Cancel").click();
        await expect.element(page.getByRole("alertdialog")).not.toBeInTheDocument();
      },
      () => button("Item actions").query(),
    ],
    [
      "the picker of \"Move to…\"",
      async () => {
        await button("Item actions").click();
        await page.getByRole("menuitem", { name: "Move to…" }).click();
        await closeWithEsc(() => page.getByRole("dialog"));
      },
      () => button("Item actions").query(),
    ],
    [
      "the parent menu",
      async () => {
        await button("Parent options").click();
        await closeWithEsc(() => page.getByRole("menu"));
      },
      () => button("Parent options").query(),
    ],
    [
      "a list of the rail",
      async () => {
        await button(/^Start date/).click();
        await closeWithEsc(() => page.getByRole("dialog"));
      },
      () => button(/^Start date/).query(),
    ],
    [
      "the assignee picker",
      async () => {
        await button(/^Assignees/).click();
        await expect.poll(() => slot("popover-popup")).not.toBeNull();
        // The first Esc closes the list in the popover, the next the popover.
        await userEvent.keyboard("{Escape}");
        await pause();
        if (slot("popover-popup")) await userEvent.keyboard("{Escape}");
        await expect.poll(() => slot("popover-popup")).toBeNull();
      },
      () => button(/^Assignees/).query(),
    ],
    [
      "the dialog of a new sub-item",
      async () => {
        await button("Add child").click();
        await closeWithEsc(newItemDialog);
      },
      () => button("Add child").query(),
    ],
    [
      "the dependency picker",
      async () => {
        await button("Add dependency").click();
        await closeWithEsc(() => page.getByRole("combobox", { name: "Item this one depends on" }));
      },
      () => button("Add dependency").query(),
    ],
  ];

  for (const [name, run, opener] of overlays) {
    it(`is back on ${opener ? "what opened it" : "the page"} after ${name}, and the shortcuts are heard`, async () => {
      const { shell } = await openPage();
      await run();
      const focused = opener ?? theRegion;
      await expect.poll(() => document.activeElement === focused()).toBe(true);
      await hearsShortcuts(shell, focused);
    });
  }

  it("is back in the title or the field that the person was in when the palette opened", async () => {
    const shell = seed();
    shell.state.fields.push(field("f1", "Component", "text"));
    await openPage(shell);
    for (const input of [title(), page.getByRole("textbox", { name: "Component" })]) {
      await input.click();
      await ctrlK();
      await closeWithEsc(paletteInput);
      await expect.element(input).toHaveFocus();
    }
  });

  it("is on the page, not in the title, after a title that was left with Enter", async () => {
    const { shell } = await openPage();
    await title().click();
    await userEvent.keyboard("{Enter}");
    await pageHasFocus(NAME);
    for (const [open, dialog] of [
      [ctrlK, paletteInput],
      [() => userEvent.keyboard("?"), shortcutsDialog],
    ] as const) {
      await open();
      await closeWithEsc(dialog);
      await pageHasFocus(NAME);
    }
    await hearsShortcuts(shell, theRegion);
  });

  it("is on the page after a click beside it and then the palette", async () => {
    const { shell } = await openPage();
    await title().click();
    await ctrlK();
    await closeWithEsc(paletteInput);
    await clickBeside();
    await ctrlK();
    await closeWithEsc(paletteInput);
    await pageHasFocus(NAME);
    await hearsShortcuts(shell, theRegion);
  });

  it("stays in the title when the delete dialog had been clicked beside before it closed", async () => {
    const { shell } = await openPage();
    await button("Item actions").click();
    await page.getByRole("menuitem", { name: "Delete…" }).click();
    const dialog = () => page.getByRole("alertdialog");
    await reachedByEsc(dialog);
    // The menu the dialog was opened from gives the focus to its button if it goes while nothing has it.
    await expect.poll(() => slot("menu-popup")).toBeNull();
    await userEvent.click(slot("alert-dialog-viewport") as HTMLElement, { position: { x: 5, y: 60 } });
    await expect.poll(() => document.activeElement === document.body).toBe(true);
    await userEvent.keyboard("{Escape}");
    await expect.element(dialog()).not.toBeInTheDocument();
    await expect.element(button("Item actions")).toHaveFocus();
    await typesIntoTitle(shell);
  });

  for (const [name, open, overlay] of [
    ["the palette", ctrlK, paletteInput],
    ["the shortcuts dialog", () => userEvent.keyboard("?"), shortcutsDialog],
  ] as const) {
    it(`stays in the title when it is clicked while ${name} is closing`, async () => {
      const { shell } = await openPage();
      await open();
      await reachedByEsc(overlay);
      await userEvent.keyboard("{Escape}");
      // A click waits for what still covers the title, so the focus goes there at once.
      pageTitle().focus();
      await typesIntoTitle(shell);
      await expect.element(overlay()).not.toBeInTheDocument();
    });
  }

  it("stays in the title when the person goes there while the panel over the page is closing", async () => {
    const { shell } = await openPage();
    await button(/^Start date/).click();
    await closeWithEsc(() => page.getByRole("dialog"));
    await ctrlK();
    await paletteInput().fill("KEEL-4");
    await expect.element(page.getByRole("option", { name: /KEEL-4/ })).toHaveAttribute("data-highlighted");
    await userEvent.keyboard("{Enter}");
    await reachedByEsc(() => page.getByRole("dialog", { name: "Item details" }));
    const input = pageTitle();
    await userEvent.keyboard("{Escape}");
    input.focus();
    await expect.poll(popup).toBeNull();
    await pause();
    expect(document.activeElement).toBe(input);
    expect(commandsOf(shell, "update_item")).toEqual([]);
  });

  it("leaves a list of the rail that is opened while the panel over the page is closing", async () => {
    await openPage();
    await ctrlK();
    await paletteInput().fill("KEEL-4");
    await expect.element(page.getByRole("option", { name: /KEEL-4/ })).toHaveAttribute("data-highlighted");
    await userEvent.keyboard("{Enter}");
    await reachedByEsc(() => page.getByRole("dialog", { name: "Item details" }));
    const priority = itemPage()!.querySelector<HTMLElement>("[aria-label=Priority]")!;
    await userEvent.keyboard("{Escape}");
    priority.focus();
    await userEvent.keyboard("{Enter}");
    await expect.poll(popup).toBeNull();
    await pause();
    await expect.element(page.getByRole("listbox")).toBeInTheDocument();
    expect(slot("select-popup")!.contains(document.activeElement)).toBe(true);
  });

  it("is on the page, not on a control used before, after the new item dialog", async () => {
    const { shell } = await openPage();
    await button(/^Start date/).click();
    await closeWithEsc(() => page.getByRole("dialog"));
    await expect.element(button(/^Start date/)).toHaveFocus();
    await clickBeside();
    await userEvent.keyboard("c");
    await closeWithEsc(newItemDialog);
    await pageHasFocus(NAME);
    await hearsShortcuts(shell, theRegion);
  });

  // The editor the dialog was opened from is hidden by then: it cannot take the focus back.
  it("is on the page after a dialog that was opened from the description's editor", async () => {
    const { shell } = await openPage();
    await button(/^Start date/).click();
    await closeWithEsc(() => page.getByRole("dialog"));
    await button("Edit description").click();
    await expect.poll(() => document.activeElement?.closest(".cm-editor")).toBeTruthy();
    await runCommand("new item", "New item C");
    await closeWithEsc(newItemDialog);
    await pageHasFocus(NAME);
    await hearsShortcuts(shell, theRegion);
  });

  it("is on the page after what had it was removed", async () => {
    await openPage();
    await button(/^Remove KEEL-4/).click();
    await button("Undo").click();
    await expect.element(button("Undo")).not.toBeInTheDocument();
    await pageHasFocus(NAME);
  });

  it("is on the chevron that replaces the one a move was made from", async () => {
    const { shell } = await openPage();
    await button("Parent options").click();
    await page.getByRole("menuitem", { name: "Move to the top of Keel" }).click();
    await expect.poll(() => commandsOf(shell, "move_item").length).toBe(1);
    await expect.poll(() => slot("header-bar")?.textContent).not.toContain("First release");
    await pause();
    await expect.element(button("Parent options")).toHaveFocus();
  });

  it("is on the chevron that replaces the one a move was made from when the move is answered late", async () => {
    const { shell } = await openPage();
    let release = () => {};
    shell.state.lateAnswers.set("core_execute:move_item", new Promise<void>((resolve) => (release = resolve)));
    await button("Parent options").click();
    await page.getByRole("menuitem", { name: "Move to the top of Keel" }).click();
    // The item is read under its new parent, and the page has had its turn at the focus.
    await expect.poll(() => slot("header-bar")?.textContent).not.toContain("First release");
    await pause();
    release();
    await pause();
    await expect.element(button("Parent options")).toHaveFocus();
  });

  it("is on the chevron that replaces the one a move was made from when the new crumbs are read late", async () => {
    const { shell } = await openPage();
    let release = () => {};
    shell.state.gates.set("core_query:get_project", new Promise<void>((resolve) => (release = resolve)));
    await button("Parent options").click();
    await page.getByRole("menuitem", { name: "Move to the top of Keel" }).click();
    // No chevron is drawn while the new crumbs are read, and the page takes the focus nothing has.
    await expect.poll(() => slot("header-bar")?.textContent).not.toContain("First release");
    await pageHasFocus(NAME);
    shell.state.gates.delete("core_query:get_project");
    release();
    await expect.element(button("Parent options")).toHaveFocus();
  });

  it("is on the page after a panel that opened over it from an address closed", async () => {
    const shell = seed();
    await renderApp(`${PAGE}?item=t2`);
    await expect.poll(popup).not.toBeNull();
    await page.getByRole("button", { name: "Close" }).click();
    await expect.poll(popup).toBeNull();
    await pageHasFocus(NAME);
    await hearsShortcuts(shell, theRegion);
  });

  it("is on the page after a panel that nothing had the focus in closed", async () => {
    seed();
    await renderApp(`${PAGE}?item=t2`);
    // A panel that has yet to take the focus would take it after the title was left.
    await reachedByEsc(itemPanel);
    const panelTitle = () => popup()!.querySelector<HTMLInputElement>("input[aria-label=Title]");
    await expect.poll(() => panelTitle()?.value).toBe("Choose the tool");
    await userEvent.click(panelTitle()!);
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => document.activeElement === document.body).toBe(true);
    await userEvent.keyboard("{Escape}");
    await expect.poll(popup).toBeNull();
    await pageHasFocus(NAME);
  });

  // Each way to ask for the page that is already on show.
  const again: [name: string, run: () => Promise<void>][] = [
    [
      "Shift and Enter in the palette",
      async () => {
        await search("KEEL-2");
        await shiftEnter();
      },
    ],
    [
      "Shift and Enter in the palette with the caret in the title",
      async () => {
        await title().click();
        await search("KEEL-2");
        await shiftEnter();
      },
    ],
    [
      "the button of its panel",
      async () => {
        await title().click();
        await search("KEEL-2");
        await userEvent.keyboard("{Enter}");
        await openButton().click();
      },
    ],
    [
      "Alt and Enter in its panel",
      async () => {
        await search("KEEL-2");
        await userEvent.keyboard("{Enter}");
        await reachedByEsc(itemPanel);
        await altEnter();
      },
    ],
    [
      "Alt and Enter in its panel, opened while a control of the page had the focus",
      async () => {
        await button(/^Start date/).click();
        await closeWithEsc(() => page.getByRole("dialog"));
        await search("KEEL-2");
        await userEvent.keyboard("{Enter}");
        await reachedByEsc(itemPanel);
        await altEnter();
      },
    ],
    [
      "Shift and Enter over its panel",
      async () => {
        await search("KEEL-2");
        await userEvent.keyboard("{Enter}");
        // A panel that has yet to take the focus would take it from the palette.
        await reachedByEsc(itemPanel);
        await search("KEEL-2");
        await shiftEnter();
      },
    ],
  ];

  for (const [name, run] of again) {
    it(`is on the page after ${name} of the item on show, with no entry more to go back through`, async () => {
      const { shell, router } = await openPage();
      expect(router.history.location.state.__TSR_index).toBe(1);
      await run();
      await expect.poll(popup).toBeNull();
      await expect.element(paletteInput()).not.toBeInTheDocument();
      await pageHasFocus(NAME);
      await pause();
      await pageHasFocus(NAME);
      expect(router.history.location.state.__TSR_index).toBe(1);
      expect(router.history.location.href).toBe(PAGE);
      await hearsShortcuts(shell, theRegion);

      router.history.back();
      await expect.poll(() => router.state.location.pathname).toBe("/projects/p1/list");
      expect(router.state.location.search).toEqual({});
    });
  }
});
