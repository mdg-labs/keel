// What a key does on a select whose list is closed, on the surfaces of the whole app that have one.
// The stylesheet places the popups and the item page's rail.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { field, installMockCore, node, workflow } from "@/test/mock-core";

const TODO = "s-todo";
/** A status a `g` then `l` would jump to if the closed trigger still had typeahead. */
const LATER = "s-later";

/** The project `p1` with the task `i1`, without a priority, and a select field "Component". */
function seed() {
  const shell = installMockCore();
  const component = field("f1", "Component", "single_select", ["Api", "Core"]);
  shell.state.fields.push(component);
  const project = node("p1", "project", "KEEL", "Keel");
  project.workflow = "w1";
  project.enabled_fields = [component.id];
  shell.state.projects.push(project);
  shell.state.workflows.push(
    workflow("w1", [
      { id: TODO, name: "To do", category: "todo", color: "#6b7280" },
      { id: LATER, name: "Later", category: "todo", color: "#6b7280" },
    ]),
  );
  const item = node("i1", "task", "KEEL-1", "Write the docs");
  item.status = TODO;
  shell.state.items.push(item);
  shell.state.itemProjects.set("i1", "p1");
  return shell;
}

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

const PANEL = "/projects/p1/list?item=i1";
const PAGE = "/projects/p1/items/i1";

const select = (name: string) => page.getByRole("combobox", { name, exact: true });
const listbox = () => page.getByRole("listbox");
const option = (name: string) => page.getByRole("option", { name });
const newItem = () => page.getByRole("dialog", { name: "New item", exact: true });
const shortcuts = () => page.getByRole("dialog", { name: "Keyboard shortcuts", exact: true });

/**
 * Opens the item's page or panel and waits until it has taken the focus. Each does so frames after
 * it is drawn, and the page, doing it late, takes the focus from the closing list of a select.
 */
async function openItem(path: typeof PANEL | typeof PAGE) {
  const app = await renderApp(path);
  await expect.element(select("Priority")).toBeInTheDocument();
  await expect
    .poll(() =>
      document.activeElement?.closest(
        path === PAGE ? "[data-slot=item-page-region]" : "[data-slot=drawer-popup]",
      ),
    )
    .toBeTruthy();
  return app;
}

async function focus(name: string): Promise<HTMLElement> {
  await expect.element(select(name)).toBeInTheDocument();
  const element = select(name).element() as HTMLElement;
  element.focus();
  await expect.element(select(name)).toHaveFocus();
  return element;
}

/**
 * Opens the list of the select with the focus. A value typed into the closed trigger is set at the
 * key, before this, so the list then shows which one it holds.
 */
async function openList(key = "{Enter}") {
  await userEvent.keyboard(key);
  await expect.element(listbox()).toBeInTheDocument();
}

async function closeList(trigger: string) {
  await userEvent.keyboard("{Escape}");
  await expect.element(listbox()).not.toBeInTheDocument();
  await expect.element(select(trigger)).toHaveFocus();
}

const SELECTS = [
  { name: "Status", held: "To do", typed: "Later" },
  { name: "Priority", held: "No priority", typed: "Low" },
] as const;

const SURFACES = [
  ["the item's panel", PANEL],
  ["the item's page", PAGE],
] as const;

describe.each(SURFACES)("a closed select in %s", (_surface, path) => {
  it.each(SELECTS)("$name changes nothing for g and l", async ({ name, held, typed }) => {
    const shell = seed();
    const { router } = await openItem(path);
    await focus(name);
    const at = router.state.location.href;

    await userEvent.keyboard("gl");
    await openList();

    await expect.element(option(held)).toHaveAttribute("aria-selected", "true");
    await expect.element(option(typed)).toHaveAttribute("aria-selected", "false");
    expect(shell.callsOf("core_execute")).toEqual([]);
    expect(router.state.location.href).toBe(at);
  });

  it.each(SELECTS)("$name moves the highlight by typeahead while its list is open", async ({ name, typed }) => {
    const shell = seed();
    await openItem(path);
    await focus(name);
    await openList();

    await userEvent.keyboard(typed.slice(0, 2));
    await expect.element(option(typed)).toHaveAttribute("data-highlighted");
    await closeList(name);
    expect(shell.callsOf("core_execute")).toEqual([]);
  });

  it.each(["{Enter}", " ", "{ArrowDown}", "{ArrowUp}"])("still opens with %j", async (key) => {
    seed();
    await openItem(path);
    await focus("Priority");
    await openList(key);
    await closeList("Priority");
  });
});

describe("the trigger of a select", () => {
  it("opens with Space after a press on it that did not become a click", async () => {
    seed();
    await openItem(PAGE);
    const trigger = await focus("Priority");
    // A press that is dragged off the button and released elsewhere: no click follows it.
    trigger.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, pointerType: "mouse" }));

    await openList(" ");
  });

  it("moves the highlight by typeahead when it has the focus and its list is open", async () => {
    seed();
    await renderApp("/projects/p1/list");
    await expect.element(page.getByRole("link", { name: /KEEL Keel/ })).toBeInTheDocument();
    await userEvent.keyboard("c");
    await expect.element(newItem()).toBeInTheDocument();
    const trigger = await focus("Priority: none");
    await openList();
    await expect.poll(() => document.activeElement === trigger).toBe(false);
    trigger.focus();

    await userEvent.keyboard("h");

    await expect.element(option("High")).toHaveAttribute("data-highlighted");
  });
});

describe("the global shortcuts on a closed select", () => {
  it.each(SELECTS)("are heard on the item's page: c and ? on $name", async ({ name }) => {
    seed();
    await openItem(PAGE);

    await focus(name);
    await userEvent.keyboard("?");
    await expect.element(shortcuts()).toBeInTheDocument();
    await userEvent.keyboard("{Escape}");
    await expect.element(shortcuts()).not.toBeInTheDocument();

    await focus(name);
    await userEvent.keyboard("c");
    await expect.element(newItem()).toBeInTheDocument();
  });

  it("are not heard in the item's panel, which keeps its keys", async () => {
    seed();
    await openItem(PANEL);
    await focus("Priority");

    await userEvent.keyboard("?c");
    await openList();

    expect(shortcuts().elements()).toEqual([]);
    expect(newItem().elements()).toEqual([]);
  });

  it("are heard on a cell of the list: g and b go to the board", async () => {
    const shell = seed();
    const { router } = await renderApp("/projects/p1/list");
    await focus("Status: To do");

    await userEvent.keyboard("gb");

    await expect.poll(() => router.state.location.pathname).toBe("/projects/p1/board");
    expect(shell.callsOf("core_execute")).toEqual([]);
  });
});

describe("the other selects", () => {
  it("of a custom field changes nothing for a letter", async () => {
    const shell = seed();
    await openItem(PAGE);
    await focus("Component");

    await userEvent.keyboard("c");
    await expect.element(newItem()).toBeInTheDocument();

    expect(shell.callsOf("core_execute")).toEqual([]);
  });

  it("of the New item dialog changes nothing for a letter", async () => {
    seed();
    await renderApp("/projects/p1/list");
    await expect.element(page.getByRole("link", { name: /KEEL Keel/ })).toBeInTheDocument();
    await userEvent.keyboard("c");
    await expect.element(newItem()).toBeInTheDocument();
    await focus("Priority: none");

    await userEvent.keyboard("h");
    await openList();

    await expect.element(option("High")).toHaveAttribute("aria-selected", "false");
    await closeList("Priority: none");
  });

  it("of a page changes nothing for a letter, and hears the shortcuts", async () => {
    seed();
    await renderApp("/search");
    await focus("Project");

    await userEvent.keyboard("k");
    await openList();
    await expect.element(option("Keel")).toHaveAttribute("aria-selected", "false");
    await closeList("Project");

    await userEvent.keyboard("/");
    await expect.element(page.getByRole("searchbox", { name: "Search items" })).toHaveFocus();
  });
});
