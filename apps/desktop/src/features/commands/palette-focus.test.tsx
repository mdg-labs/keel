// Where the focus goes when the palette closes that was opened while a panel or a dialog was still
// closing (docs/design.md section 6.10). The whole app is drawn, since the panel, the dialogs and
// the views each have their own part in it.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { localToday } from "@/features/filters/ast";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node, workflow } from "@/test/mock-core";

/** A shell with the project `p1` and two tasks to do. */
function seed() {
  const shell = installMockCore();
  const project = node("p1", "project", "KEEL", "Keel");
  project.workflow = "w1";
  shell.state.projects.push(project);
  shell.state.workflows.push(
    workflow("w1", [{ id: "s-todo", name: "To do", category: "todo", color: "#6b7280" }]),
  );
  for (const index of [1, 2]) {
    const item = node(`t${index}`, "task", `KEEL-${index}`, `Task ${index}`);
    item.status = "s-todo";
    shell.state.items.push(item);
  }
  return shell;
}

// A surface takes long to close, so that the palette is certainly opened while it does.
const slow = document.createElement("style");
slow.textContent =
  "[data-slot=drawer-popup], [data-slot=dialog-popup] { transition-duration: 1500ms !important; }";

beforeEach(async () => {
  await page.viewport(1280, 800);
  installMatchMedia(false);
  window.localStorage.clear();
});

afterEach(async () => {
  await cleanup();
  slow.remove();
  clearMocks();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  window.localStorage.clear();
});

const title = (name: string) => page.getByRole("button", { name, exact: true });
const paletteField = () =>
  page.getByRole("combobox", { name: "Search items or run a command" });
const paletteShown = () => document.querySelector("[data-slot=command-dialog-popup]");
const addButton = () => page.getByRole("button", { name: "New item", exact: true });

async function openView(view: "list" | "board") {
  const shell = seed();
  await renderApp(`/projects/p1/${view}`);
  await expect.element(title("Task 2")).toBeInTheDocument();
  return shell;
}

/** Puts the focus on a task's title, where the view's keys start. */
async function focusTitle(name: string) {
  (title(name).element() as HTMLElement).focus();
  await expect.element(title(name)).toHaveFocus();
}

type Surface = {
  slot: string;
  open: () => Promise<unknown>;
  whileClosing?: (popup: HTMLElement) => void;
};

const PANEL: Surface = {
  slot: "drawer-popup",
  open: () => userEvent.keyboard("{Enter}"),
};
const SHORTCUTS: Surface = { slot: "dialog-popup", open: () => userEvent.keyboard("?") };
const NEW_ITEM: Surface = { slot: "dialog-popup", open: () => addButton().click() };
/** The panel, opened by a click on a task's row outside its title. */
const panelOfRow = (key: string): Surface => ({
  slot: "drawer-popup",
  open: () => page.getByRole("row", { name: new RegExp(`${key} `) }).getByText(key).click(),
});

const searchField = () => page.getByRole("searchbox", { name: "Search items" });

/** The search page with both tasks as results of what is typed into its field. */
async function openSearch() {
  const shell = seed();
  await renderApp("/search");
  await searchField().fill("Task");
  await expect.element(title("Task 2")).toBeInTheDocument();
  return shell;
}

/** Opens `surface`, closes it with Esc and opens the palette while it is closing. */
async function paletteWhileClosing(surface: Surface): Promise<() => Element | null> {
  const popup = () => document.querySelector(`[data-slot=${surface.slot}]`);
  await surface.open();
  await expect.poll(() => popup()?.contains(document.activeElement)).toBe(true);
  // Only a surface that has finished opening has a closing to run. It has no animation yet while it
  // still holds its starting style.
  await expect.poll(() => popup()?.matches(":not([data-starting-style])")).toBe(true);
  await expect.poll(() => popup()?.getAnimations().length).toBe(0);
  document.head.append(slow);
  await userEvent.keyboard("{Escape}");
  await expect.poll(() => popup()?.hasAttribute("data-ending-style")).toBe(true);
  surface.whileClosing?.(popup() as HTMLElement);
  await userEvent.keyboard("{Control>}k{/Control}");
  await expect.element(paletteField()).toHaveFocus();
  expect(popup()).not.toBeNull();
  return popup;
}

/** Waits for `popup` to be gone, which its slowed closing puts off. */
const gone = (popup: () => Element | null) => expect.poll(popup, { timeout: 5000 }).toBeNull();

/** Closes the palette, once the surface under it is gone or while it still closes. */
async function closePalette(popup: () => Element | null, when: "after" | "during") {
  if (when === "after") await gone(popup);
  await userEvent.keyboard("{Escape}");
  await expect.poll(paletteShown).toBeNull();
  // The focus does not go into what is still closing, where it would go with it.
  expect(popup()?.contains(document.activeElement) ?? false).toBe(false);
  await gone(popup);
}

/** The element of the task `id` that the keys of each view start from. */
const ITEM_IN = {
  list: (id: string) => `[data-item-id="${id}"] [data-row-focus]`,
  board: (id: string) => `[data-slot=board-card][data-item-id="${id}"] [data-slot=item-card] > button`,
  calendar: (id: string) => `[data-slot=calendar-chip][data-item-id="${id}"]`,
  gantt: (id: string) => `.gantt_grid_data .gantt_row[data-task-id="${id}"]`,
};

const VIEWS = ["list", "board", "calendar", "gantt"] as const;

const itemElement = (view: keyof typeof ITEM_IN, id: string) =>
  document.querySelector<HTMLElement>(ITEM_IN[view](id));

const expectFocusOn = (element: () => Element | null) =>
  expect.poll(() => element() !== null && document.activeElement === element()).toBe(true);

/** A view with both tasks dated today, so that the calendar and the Gantt chart draw them. */
async function openDated(view: keyof typeof ITEM_IN) {
  const shell = seed();
  for (const item of shell.state.items) {
    item.start_date = localToday();
    item.due_date = localToday();
  }
  await renderApp(`/projects/p1/${view}`);
  await expect.poll(() => itemElement(view, "t2")).not.toBeNull();
  return shell;
}

async function focusItem(view: keyof typeof ITEM_IN, id: string) {
  itemElement(view, id)?.focus();
  await expectFocusOn(() => itemElement(view, id));
}

/** Chooses an item in the palette, which shows it in the panel. */
async function choose(key: string) {
  await userEvent.keyboard("{Control>}k{/Control}");
  await expect.element(paletteField()).toHaveFocus();
  await paletteField().fill(key);
  await expect
    .poll(() => document.querySelector("[data-item][data-highlighted]")?.textContent ?? "")
    .toContain(key);
  await userEvent.keyboard("{Enter}");
  await expect.poll(paletteShown).toBeNull();
}

const panelPopup = () => document.querySelector<HTMLElement>("[data-slot=drawer-popup]");

/**
 * Chooses an item in the palette and puts the focus on the panel once it shows the item: the
 * choice leaves it on whatever the panel has first, where Esc may belong to a tooltip.
 */
async function chooseIntoPanel(key: string) {
  await choose(key);
  await expect.poll(() => panelPopup()?.textContent).toContain(key);
  panelPopup()?.focus();
  await expectFocusOn(panelPopup);
}

const panelOfChoice = (key: string): Surface => ({
  slot: "drawer-popup",
  open: () => chooseIntoPanel(key),
});

const WHEN = ["after", "during"] as const;

describe.each(WHEN)("the palette, closed %s the closing of what it was opened over", (when) => {
  it.each(["list", "board"] as const)("is back on the item of the panel, on the %s", async (view) => {
    await openView(view);
    await focusTitle("Task 2");
    await closePalette(await paletteWhileClosing(PANEL), when);
    await expect.element(title("Task 2")).toHaveFocus();
  });

  it("is on the item's row after a panel that a click on the row opened", async () => {
    await openView("list");
    await focusTitle("Task 1");
    await closePalette(await paletteWhileClosing(panelOfRow("KEEL-2")), when);
    await expect.element(title("Task 2")).toHaveFocus();
  });

  it("is on the result a click on its row opened the panel of, on the search page", async () => {
    await openSearch();
    await closePalette(await paletteWhileClosing(panelOfRow("KEEL-2")), when);
    await expect.element(title("Task 2")).toHaveFocus();
  });

  it.each(VIEWS)("is on the item of a panel chosen in the palette, on the %s", async (view) => {
    await openDated(view);
    await focusItem(view, "t1");
    await closePalette(await paletteWhileClosing(panelOfChoice("KEEL-2")), when);
    await expectFocusOn(() => itemElement(view, "t2"));
  });

  it("is on the result of a panel chosen in the palette, on the search page", async () => {
    await openSearch();
    await focusTitle("Task 1");
    await closePalette(await paletteWhileClosing(panelOfChoice("KEEL-2")), when);
    await expect.element(title("Task 2")).toHaveFocus();
  });

  it("is on the panel's item after the closing panel took the focus again", async () => {
    await openView("list");
    await focusTitle("Task 1");
    const takingFocus: Surface = {
      ...panelOfRow("KEEL-2"),
      whileClosing: (popup) => {
        (document.activeElement as HTMLElement).blur();
        popup.focus();
        expect(document.activeElement).toBe(popup);
      },
    };
    await closePalette(await paletteWhileClosing(takingFocus), when);
    await expect.element(title("Task 2")).toHaveFocus();
  });

  it("is on what opened the panel where the palette only changed its item", async () => {
    await openView("list");
    await focusTitle("Task 1");
    const overPanel: Surface = {
      slot: "drawer-popup",
      open: async () => {
        await userEvent.keyboard("{Enter}");
        await expect.poll(() => panelPopup()?.contains(document.activeElement)).toBe(true);
        await chooseIntoPanel("KEEL-2");
      },
    };
    await closePalette(await paletteWhileClosing(overPanel), when);
    await expect.element(title("Task 1")).toHaveFocus();
  });

  it("is on the row after the shortcuts dialog", async () => {
    await openView("list");
    await focusTitle("Task 2");
    await closePalette(await paletteWhileClosing(SHORTCUTS), when);
    await expect.element(title("Task 2")).toHaveFocus();
  });

  it("is on the button the New item dialog was opened with", async () => {
    await openView("list");
    await closePalette(await paletteWhileClosing(NEW_ITEM), when);
    await expect.element(addButton()).toHaveFocus();
  });
});

/** Where the view's keys start once the task the panel showed is gone. */
const LEFT_IN = {
  list: () => document.querySelector(ITEM_IN.list("t1")),
  board: () => document.querySelector(ITEM_IN.board("t1")),
  calendar: () => document.querySelector('[data-slot=calendar-day][tabindex="0"]'),
  gantt: () => document.querySelector(ITEM_IN.gantt("t1")),
};

describe("the palette, closed after what it would go back to is gone", () => {
  it.each(VIEWS)(
    "is where the keys of the %s start",
    async (view) => {
      const shell = await openDated(view);
      const opener = () => itemElement(view, "t2");
      await focusItem(view, "t2");
      const popup = await paletteWhileClosing(PANEL);
      shell.state.items.splice(
        shell.state.items.findIndex((item) => item.id === "t2"),
        1,
      );
      await shell.emitChange();
      await expect.poll(opener).toBeNull();
      await closePalette(popup, "after");
      await expect.poll(() => document.activeElement === LEFT_IN[view]()).toBe(true);
    },
  );

  it("is in the search field, not on another result", async () => {
    const shell = await openSearch();
    const popup = await paletteWhileClosing(panelOfRow("KEEL-2"));
    shell.state.items.splice(
      shell.state.items.findIndex((item) => item.id === "t2"),
      1,
    );
    await shell.emitChange();
    await expect.poll(() => title("Task 2").query()).toBeNull();
    await closePalette(popup, "after");
    await expect.element(searchField()).toHaveFocus();
  });
});
