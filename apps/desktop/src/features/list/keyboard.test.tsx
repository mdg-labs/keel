// The rows, the editors' popups and the focus ring are drawn by the stylesheet.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import { WORKSPACE_INFO_KEY } from "@/lib/use-core";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node, person, refuse, workflow, workspaceInfo } from "@/test/mock-core";
import { ListView } from "./list-view";
import { renderWithCore } from "@/test/render-core";

type Shell = ReturnType<typeof installMockCore>;

const TODO = "s-todo";
const DOING = "s-doing";

/** A shell with the project `p1`, a workflow of two statuses, two people and `count` tasks. */
function seed(count: number): Shell {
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
  shell.state.people.push(person("u1", "Ada Lovelace"), person("u2", "Bob Builder"));
  for (let index = 1; index <= count; index += 1) {
    const item = node(`i${index}`, "task", `KEEL-${index}`, `Task ${index}`);
    item.status = TODO;
    item.priority = "medium";
    item.due_date = "2026-04-02";
    shell.state.items.push(item);
  }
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
  document.documentElement.classList.remove("dark");
});

const title = (n: number) => page.getByRole("button", { name: `Task ${n}`, exact: true });
const titleElement = (n: number) => title(n).element() as HTMLElement;

/** The title of the task that has the focus, or `null` when the focus is not on a row's title. */
function focused(): string | null {
  const active = document.activeElement;
  return active instanceof HTMLElement && active.matches("[data-row-focus]")
    ? (active.textContent ?? null)
    : null;
}

/** Renders the list of the app and focuses the title of the first task. */
async function openList(path = "/projects/p1/list") {
  const rendered = await renderApp(path);
  await expect.element(title(1)).toBeInTheDocument();
  return rendered;
}

async function focusRow(n: number) {
  await expect.element(title(n)).toBeInTheDocument();
  titleElement(n).focus();
  await expect.poll(focused).toBe(`Task ${n}`);
}

/** Lets a key that must do nothing have its chance to. */
const settle = () => new Promise((resolve) => setTimeout(resolve, 150));

describe("moving between the rows", () => {
  it("makes the title of one row the tab stop, and the row that had the focus last the one", async () => {
    seed(5);
    await openList();
    const stops = () =>
      [1, 2, 3, 4, 5].map((n) => titleElement(n).tabIndex);
    await expect.poll(stops).toEqual([0, -1, -1, -1, -1]);
    await focusRow(3);
    await expect.poll(stops).toEqual([-1, -1, 0, -1, -1]);
  });

  it("leaves the controls of a row other than the title tab stops, whichever row has the focus", async () => {
    seed(3);
    await openList();
    const others = (id: string) =>
      [...document.querySelectorAll<HTMLElement>(`[data-item-id="${id}"] button`)].filter(
        (button) => !button.matches("[data-row-focus]"),
      );
    await expect.poll(() => others("i2").length).toBeGreaterThan(1);
    for (const id of ["i1", "i2", "i3"]) {
      expect(others(id).map((button) => button.tabIndex)).not.toContain(-1);
    }
    await focusRow(3);
    expect(others("i2").map((button) => button.tabIndex)).not.toContain(-1);
  });

  it.each([
    ["ArrowDown", 2, 3],
    ["j", 2, 3],
    ["ArrowUp", 2, 1],
    ["k", 2, 1],
  ])("%s moves the focus from row %i to row %i", async (key, from, to) => {
    seed(5);
    await openList();
    await focusRow(from);
    await userEvent.keyboard(key === "j" || key === "k" ? key : `{${key}}`);
    await expect.poll(focused).toBe(`Task ${to}`);
  });

  it("stops at the first and the last row", async () => {
    seed(3);
    await openList();
    await focusRow(1);
    await userEvent.keyboard("{ArrowUp}k");
    await settle();
    expect(focused()).toBe("Task 1");
    await focusRow(3);
    await userEvent.keyboard("{ArrowDown}j");
    await settle();
    expect(focused()).toBe("Task 3");
  });

  it("goes to the first and the last row with Home and End", async () => {
    seed(6);
    await openList();
    await focusRow(3);
    await userEvent.keyboard("{End}");
    await expect.poll(focused).toBe("Task 6");
    await userEvent.keyboard("{Home}");
    await expect.poll(focused).toBe("Task 1");
  });

  it("moves a page, less the row that stays in view, with PageDown and PageUp", async () => {
    seed(60);
    await openList();
    const scroller = document.querySelector("[data-testid=list-scroller]") as HTMLElement;
    const row = titleElement(1).closest("[data-item-id]") as HTMLElement;
    const page_ = Math.floor(scroller.clientHeight / row.getBoundingClientRect().height) - 1;
    expect(page_).toBeGreaterThan(3);
    await focusRow(1);
    await userEvent.keyboard("{PageDown}");
    await expect.poll(focused).toBe(`Task ${1 + page_}`);
    await userEvent.keyboard("{PageDown}");
    await expect.poll(focused).toBe(`Task ${1 + 2 * page_}`);
    await userEvent.keyboard("{PageUp}");
    await expect.poll(focused).toBe(`Task ${1 + page_}`);
    await userEvent.keyboard("{PageUp}{PageUp}");
    await expect.poll(focused).toBe("Task 1");
  });

  it("scrolls the row it moves to into view", async () => {
    seed(60);
    await openList();
    await focusRow(1);
    await userEvent.keyboard("{End}");
    await expect.poll(focused).toBe("Task 60");
    const scroller = document.querySelector("[data-testid=list-scroller]") as HTMLElement;
    const row = titleElement(60).getBoundingClientRect();
    const pane = scroller.getBoundingClientRect();
    expect(row.top).toBeGreaterThanOrEqual(pane.top);
    expect(row.bottom).toBeLessThanOrEqual(pane.bottom);
  });
});

describe("the row that scrolls into view", () => {
  it("stops below the sticky column names when it is reached upwards", async () => {
    seed(60);
    await openList();
    await focusRow(1);
    await userEvent.keyboard("{End}");
    await expect.poll(focused).toBe("Task 60");
    const scroller = document.querySelector("[data-testid=list-scroller]") as HTMLElement;
    const names = document.querySelector("[role=row]") as HTMLElement;
    expect(getComputedStyle(names).position).toBe("sticky");
    let scrolled = 0;
    for (let n = 59; n >= 30; n -= 1) {
      const before = scroller.scrollTop;
      await userEvent.keyboard("{ArrowUp}");
      await expect.poll(focused).toBe(`Task ${n}`);
      if (scroller.scrollTop < before) scrolled += 1;
      const row = titleElement(n).closest("[data-item-id]") as HTMLElement;
      expect(row.getBoundingClientRect().top, `Task ${n}`).toBeGreaterThanOrEqual(
        names.getBoundingClientRect().bottom - 0.5,
      );
    }
    // The pane did scroll while the focus went up, so the check above met the sticky line.
    expect(scrolled).toBeGreaterThan(3);
  });
});

/**
 * Presses Tab (or Shift+Tab) until the focus leaves the rows, and checks after each press that the
 * element that has it is whole inside the pane and below `above`, the bottom of what sticks to the
 * top. Returns the elements the focus stopped on inside the rows.
 */
async function tabThroughRows(options: { back: boolean; above: () => number }) {
  const scroller = document.querySelector("[data-testid=list-scroller]") as HTMLElement;
  const stops: HTMLElement[] = [];
  for (let press = 0; press < 2000; press += 1) {
    await userEvent.keyboard(options.back ? "{Shift>}{Tab}{/Shift}" : "{Tab}");
    const active = document.activeElement as HTMLElement;
    if (!active.closest("[data-item-id]")) break;
    stops.push(active);
    const box = active.getBoundingClientRect();
    const label = `${active.closest("[data-item-id]")?.getAttribute("data-item-id")} ${active.getAttribute("aria-label") ?? active.textContent}`;
    expect(box.top, label).toBeGreaterThanOrEqual(options.above() - 0.5);
    expect(box.bottom, label).toBeLessThanOrEqual(scroller.getBoundingClientRect().bottom + 0.5);
  }
  return stops;
}

describe("a row reached with Tab or Shift+Tab", () => {
  it("stays whole below the sticky column names, going up from the last row and back down", async () => {
    seed(30);
    await openList();
    await focusRow(1);
    await userEvent.keyboard("{End}");
    await expect.poll(focused).toBe("Task 30");
    const scroller = document.querySelector("[data-testid=list-scroller]") as HTMLElement;
    const names = document.querySelector("[role=row]") as HTMLElement;
    expect(getComputedStyle(names).position).toBe("sticky");
    const above = () => names.getBoundingClientRect().bottom;

    const up = await tabThroughRows({ back: true, above });
    // Every row's controls were met, and the pane scrolled to the first row on the way.
    expect(up.length).toBeGreaterThan(30 * 4);
    expect(scroller.scrollTop).toBe(0);

    await focusRow(1);
    const down = await tabThroughRows({ back: false, above });
    expect(down.length).toBeGreaterThan(30 * 4);
    expect(scroller.scrollTop).toBeGreaterThan(0);
  }, 60_000);

  it("does not scroll the pane when the focus comes to the names in the sticky line", async () => {
    seed(60);
    await openList();
    await focusRow(1);
    await userEvent.keyboard("{End}");
    await expect.poll(focused).toBe("Task 60");
    const scroller = document.querySelector("[data-testid=list-scroller]") as HTMLElement;
    const buttons = [...document.querySelectorAll<HTMLElement>(
        "[role=columnheader] :is(button, [tabindex=\"0\"])",
      )];
    expect(buttons.length).toBeGreaterThan(2);
    const top = scroller.scrollTop;
    expect(top).toBeGreaterThan(0);
    buttons[0]!.focus();
    await expect.poll(() => document.activeElement).toBe(buttons[0]);
    for (const button of buttons.slice(1)) {
      await userEvent.keyboard("{Tab}");
      await expect.poll(() => document.activeElement).toBe(button);
    }
    await settle();
    expect(scroller.scrollTop).toBe(top);
  });
});

describe("the item's panel", () => {
  it("opens with Enter on the focused row", async () => {
    seed(3);
    const { router } = await openList();
    await focusRow(2);
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => router.state.location.search).toMatchObject({ item: "i2" });
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Task 2");
  });

  it("closes with Esc and puts the focus back on the row", async () => {
    seed(3);
    const { router } = await openList();
    await focusRow(2);
    await userEvent.keyboard("{Enter}");
    await expect.element(page.getByRole("textbox", { name: "Title" })).toBeInTheDocument();
    await userEvent.keyboard("{Escape}");
    await expect.element(page.getByRole("textbox", { name: "Title" })).not.toBeInTheDocument();
    expect(router.state.location.search).not.toHaveProperty("item");
    await expect.poll(focused).toBe("Task 2");
  });

  it("puts the focus back on the row of a panel that a click opened", async () => {
    seed(3);
    await openList();
    await page.getByRole("row", { name: /KEEL-2 / }).getByText("KEEL-2", { exact: true }).click();
    await expect.element(page.getByRole("textbox", { name: "Title" })).toBeInTheDocument();
    await userEvent.keyboard("{Escape}");
    await expect.element(page.getByRole("textbox", { name: "Title" })).not.toBeInTheDocument();
    await expect.poll(focused).toBe("Task 2");
  });
});

describe("changing the focused row", () => {
  it("opens the status editor with s", async () => {
    seed(3);
    await openList();
    await focusRow(2);
    await userEvent.keyboard("s");
    await expect
      .element(page.getByRole("option", { name: "In progress", exact: true }))
      .toBeInTheDocument();
  });

  it("opens the priority editor with p", async () => {
    seed(3);
    await openList();
    await focusRow(2);
    await userEvent.keyboard("p");
    await expect.element(page.getByRole("option", { name: "High", exact: true })).toBeInTheDocument();
  });

  it("opens the assignee editor with a, with the focus in it and no letter typed into it", async () => {
    seed(3);
    await openList();
    await focusRow(2);
    await userEvent.keyboard("a");
    const field = page.getByRole("combobox", { name: "Add assignee" });
    await expect.element(field).toBeInTheDocument();
    await expect.element(field).toHaveValue("");
  });

  it("opens the due date editor with d", async () => {
    seed(3);
    await openList();
    await focusRow(2);
    await userEvent.keyboard("d");
    await expect.element(page.getByRole("button", { name: "Clear due date" })).toBeInTheDocument();
  });

  it("changes the row that has the focus, and no other", async () => {
    const shell = seed(3);
    await openList();
    await focusRow(2);
    await userEvent.keyboard("s");
    await page.getByRole("option", { name: "In progress", exact: true }).click();
    await expect
      .poll(() =>
        shell
          .callsOf("core_execute:set_status")
          .map((call) => (call.payload as { command: unknown }).command),
      )
      .toEqual([{ type: "set_status", id: "i2", status: DOING }]);
  });

  it("asks before it deletes, with Delete", async () => {
    const shell = seed(3);
    await openList();
    await focusRow(2);
    await userEvent.keyboard("{Delete}");
    const dialog = page.getByRole("alertdialog", { name: "Delete KEEL-2 Task 2?" });
    await expect.element(dialog).toBeInTheDocument();
    expect(shell.callsOf("core_execute:delete_item")).toEqual([]);

    await dialog.getByRole("button", { name: "Cancel" }).click();
    await expect.element(dialog).not.toBeInTheDocument();
    expect(shell.callsOf("core_execute:delete_item")).toEqual([]);
    await expect.poll(focused).toBe("Task 2");

    await userEvent.keyboard("{Delete}");
    await page.getByRole("button", { name: "Delete item" }).click();
    await expect
      .poll(() =>
        shell
          .callsOf("core_execute:delete_item")
          .map((call) => (call.payload as { command: unknown }).command),
      )
      .toEqual([{ type: "delete_item", id: "i2" }]);
  });

  it("does nothing in a read-only workspace, where the controls they open are disabled", async () => {
    const shell = seed(2);
    const { client } = await renderWithCore(
      <ListView onOpenItem={() => {}} onSortsChange={() => {}} projectId="p1" sorts={[]} />,
    );
    client.setQueryData(WORKSPACE_INFO_KEY, workspaceInfo(true));
    await focusRow(1);
    await userEvent.keyboard("spad{Delete}");
    await settle();
    expect(page.getByRole("option").elements()).toEqual([]);
    expect(page.getByRole("combobox", { name: "Add assignee" }).elements()).toEqual([]);
    expect(page.getByRole("button", { name: "Clear due date" }).elements()).toEqual([]);
    expect(page.getByRole("alertdialog").elements()).toEqual([]);
    expect(shell.callsOf("core_execute")).toEqual([]);
  });
});

describe("keys that belong to a field or an editor", () => {
  it("are text in the quick-add field, which no key of the list or of the layer touches", async () => {
    seed(3);
    await openList();
    const field = page.getByRole("textbox", { name: /New task title/ });
    await field.click();
    await userEvent.keyboard("jksc?d");
    await expect.element(field).toHaveValue("jksc?d");
    await settle();
    expect(page.getByRole("dialog").elements()).toEqual([]);
    expect(page.getByRole("option").elements()).toEqual([]);
    expect(document.activeElement).toBe(field.element());
  });

  it("are text in the field of an open editor", async () => {
    seed(3);
    await openList();
    await focusRow(2);
    await userEvent.keyboard("a");
    const field = page.getByRole("combobox", { name: "Add assignee" });
    await expect.element(field).toHaveFocus();
    await userEvent.keyboard("dsj");
    await expect.element(field).toHaveValue("dsj");
    expect(page.getByRole("button", { name: "Clear due date" }).elements()).toEqual([]);
  });

  it("are left to the control of another cell that has the focus", async () => {
    const shell = seed(3);
    await openList();
    const status = page.getByRole("row", { name: /KEEL-2 / }).getByRole("combobox", {
      name: "Status: To do",
    });
    (status.element() as HTMLElement).focus();
    await userEvent.keyboard("j");
    await settle();
    expect(focused()).toBeNull();
    expect(shell.callsOf("core_execute")).toEqual([]);
  });
});

describe("a list that has no rows to move between", () => {
  const keys = "jk{ArrowDown}{ArrowUp}{Home}{End}{PageDown}{PageUp}spad{Delete}";

  it("ignores the keys while the items load, and still runs the shortcuts of the app", async () => {
    const shell = seed(2);
    let release = () => {};
    shell.state.gates.set(
      "core_query:items",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    const { router } = await renderApp("/projects/p1/list");
    await expect.element(page.getByRole("status", { name: "Loading items" })).toBeInTheDocument();
    await userEvent.keyboard(keys);
    await settle();
    expect(page.getByRole("dialog").elements()).toEqual([]);
    expect(page.getByRole("option").elements()).toEqual([]);
    expect(router.state.location.search).not.toHaveProperty("item");

    await userEvent.keyboard("c");
    await expect.element(page.getByRole("dialog", { name: "New item" })).toBeInTheDocument();
    release();
  });

  it("ignores the keys in an empty list, and still runs the shortcuts of the app", async () => {
    seed(0);
    const { router } = await renderApp("/projects/p1/list");
    await expect.element(page.getByText("No items yet", { exact: true })).toBeInTheDocument();
    (page.getByRole("button", { name: "Add item", exact: true }).element() as HTMLElement).focus();
    await userEvent.keyboard(keys);
    await settle();
    expect(page.getByRole("dialog").elements()).toEqual([]);
    expect(page.getByRole("option").elements()).toEqual([]);
    expect(router.state.location.search).not.toHaveProperty("item");

    await userEvent.keyboard("c");
    await expect.element(page.getByRole("dialog", { name: "New item" })).toBeInTheDocument();
  });

  it("ignores the keys in the error state, and still runs the shortcuts of the app", async () => {
    const shell = seed(2);
    shell.state.failNext.set(
      "core_query:items",
      refuse({ kind: "storage", message: "the index is unreadable" }),
    );
    const { router } = await renderApp("/projects/p1/list");
    await expect
      .element(page.getByText("The items could not be loaded", { exact: true }))
      .toBeInTheDocument();
    await userEvent.keyboard(keys);
    await settle();
    expect(page.getByRole("dialog").elements()).toEqual([]);
    expect(page.getByRole("option").elements()).toEqual([]);
    expect(router.state.location.search).not.toHaveProperty("item");

    await userEvent.keyboard("c");
    await expect.element(page.getByRole("dialog", { name: "New item" })).toBeInTheDocument();
  });
});

describe("the focus of a row", () => {
  it.each(["light", "dark"])("is an inset 2px ring in the %s theme", async (theme) => {
    seed(2);
    if (theme === "dark") document.documentElement.classList.add("dark");
    await openList();
    const row = titleElement(1).closest("[data-item-id]") as HTMLElement;
    expect(getComputedStyle(row).boxShadow).toBe("none");
    await focusRow(1);
    // `:focus-visible` follows the keyboard: the focus came from a script, after keys were used.
    await userEvent.keyboard("j");
    await expect.poll(focused).toBe("Task 2");
    const ring = getComputedStyle(
      titleElement(2).closest("[data-item-id]") as HTMLElement,
    ).boxShadow;
    expect(ring).toContain("inset");
    expect(ring).toContain("2px");
    // The ring has a colour of its own, not a transparent one.
    expect(ring).toMatch(/(color\(srgb [^)]*\)|rgb\([^)]*\)) 0px 0px 0px 2px inset/);
  });
});
