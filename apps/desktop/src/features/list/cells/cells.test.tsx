// The editors' popups are placed by the stylesheet; without it they flip between the sides of
// their trigger while they open, and a click can miss.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { installMatchMedia } from "@/test/match-media";
import { WORKSPACE_INFO_KEY } from "@/lib/use-core";
import {
  installMockCore,
  node,
  PERSON,
  person,
  refuse,
  workflow,
  workspaceInfo,
} from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
import { ListView } from "../list-view";

type Shell = ReturnType<typeof installMockCore>;

const TODO = "s-todo";
const DOING = "s-doing";
const DONE = "s-done";

/**
 * A shell with the project `p1`, a workflow whose allow-list leaves To do -> Done out, three
 * people, the task `i1` with a value in every editable field and the task `i2` with none.
 */
function seed(): Shell {
  const shell = installMockCore();
  const project = node("p1", "project", "KEEL", "Keel");
  project.workflow = "w1";
  shell.state.projects.push(project);
  const flow = workflow("w1", [
    { id: TODO, name: "To do", category: "todo", color: "#6b7280" },
    { id: DOING, name: "In progress", category: "in_progress", color: "#3b82f6" },
    { id: DONE, name: "Done", category: "done", color: "#22c55e" },
  ]);
  flow.transitions = [
    [TODO, DOING],
    [DOING, TODO],
    [DOING, DONE],
  ];
  shell.state.workflows.push(flow);
  shell.state.people.push(
    person(PERSON, "Me"),
    person("u1", "Ada Lovelace"),
    person("u2", "Bob Builder"),
    person("u3", "Gone Person", true),
  );
  const full = node("i1", "task", "KEEL-1", "Full row");
  full.status = TODO;
  full.priority = "medium";
  full.due_date = "2026-04-02";
  full.assignees = ["u1"];
  const bare = node("i2", "task", "KEEL-2", "Bare row");
  bare.status = TODO;
  shell.state.items.push(full, bare);
  return shell;
}

/** Renders the list; `readOnly` has it know the workspace is read-only, as the shell does once it has opened it. */
async function open(options: { readOnly?: boolean } = {}) {
  const onOpenItem = vi.fn();
  const { client } = await renderWithCore(
    <ListView onOpenItem={onOpenItem} onSortsChange={() => {}} projectId="p1" sorts={[]} />,
  );
  if (options.readOnly) client.setQueryData(WORKSPACE_INFO_KEY, workspaceInfo(true));
  await expect.element(page.getByRole("button", { name: "Full row" })).toBeInTheDocument();
  return onOpenItem;
}

const full = () => page.getByRole("row", { name: /KEEL-1/ });
const bare = () => page.getByRole("row", { name: /KEEL-2/ });

/** Lets a click that must open nothing have its chance to. */
const settle = () => new Promise((resolve) => setTimeout(resolve, 150));

function commandsOf(shell: Shell, type: string) {
  return shell
    .callsOf(`core_execute:${type}`)
    .map((call) => (call.payload as { command: unknown }).command);
}

/** Holds the next command of `type` until the returned function is called. */
function hold(shell: Shell, type: string): () => void {
  let release: () => void = () => {};
  shell.state.gates.set(
    `core_execute:${type}`,
    new Promise<void>((resolve) => {
      release = resolve;
    }),
  );
  return release;
}

function refuseNext(shell: Shell, type: string, message: string) {
  shell.state.failNext.set(`core_execute:${type}`, refuse({ kind: "validation", message }));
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

describe("the dates", () => {
  const timeOf = (cell: string) =>
    full().element().querySelector(`[role=cell] ${cell}`) as HTMLElement;

  it("shows the start and due dates relative to today within a week, with the exact date on hover", async () => {
    vi.useFakeTimers({ now: new Date(2026, 3, 1, 12, 0, 0), toFake: ["Date"] });
    const shell = seed();
    shell.state.items[0]!.start_date = "2026-03-28";
    await open();
    const times = [...full().element().querySelectorAll("[role=cell] time")] as HTMLElement[];
    expect(times.map((time) => time.textContent)).toEqual(["4 days ago", "Tomorrow"]);
    expect(times.map((time) => time.getAttribute("datetime"))).toEqual(["2026-03-28", "2026-04-02"]);
    expect(times.map((time) => time.getAttribute("title"))).toEqual(["Mar 28, 2026", "Apr 2, 2026"]);
    expect(timeOf("time")).toBe(times[0]);
  });

  it("shows the absolute date beyond a week", async () => {
    vi.useFakeTimers({ now: new Date(2026, 3, 5, 12, 0, 0), toFake: ["Date"] });
    const shell = seed();
    shell.state.items[0]!.start_date = "2026-03-20";
    await open();
    const times = [...full().element().querySelectorAll("[role=cell] time")] as HTMLElement[];
    expect(times.map((time) => time.textContent)).toEqual(["Mar 20, 2026", "3 days ago"]);
  });
});

describe("the status cell", () => {
  it("shows the status as a mark in its category's shape and colour, beside its name", async () => {
    seed();
    await open();
    await expect.element(full().getByText("To do", { exact: true })).toBeInTheDocument();
    // The name is the text beside the mark, so the mark is hidden from assistive technology.
    const mark = full().element().querySelector("[data-slot=status-mark]") as SVGElement;
    expect(mark.closest("[aria-hidden=true]")).not.toBeNull();
    expect(mark.getAttribute("data-category")).toBe("todo");
    expect(getComputedStyle(mark).color).toBe("rgb(107, 114, 128)");
  });

  it("sends set_status for the row, shows a spinner meanwhile and the new status after the refetch", async () => {
    const shell = seed();
    await open();
    const release = hold(shell, "set_status");
    await full().getByRole("combobox", { name: "Status: To do" }).click();
    await page.getByRole("option", { name: "In progress", exact: true }).click();
    await expect.element(full().getByRole("status", { name: "Loading" })).toBeInTheDocument();
    await expect.element(full().getByRole("combobox", { name: "Status: To do" })).toBeInTheDocument();
    expect(commandsOf(shell, "set_status")).toEqual([
      { type: "set_status", id: "i1", status: DOING },
    ]);
    release();
    await expect
      .element(full().getByRole("combobox", { name: "Status: In progress" }))
      .toBeInTheDocument();
    await expect.element(full().getByRole("status", { name: "Loading" })).not.toBeInTheDocument();
  });

  it("restores the old status and shows the core's message when the move is refused", async () => {
    const shell = seed();
    await open();
    refuseNext(
      shell,
      "set_status",
      "invalid: the workflow does not allow moving from s-todo to s-doing",
    );
    await full().getByRole("combobox", { name: "Status: To do" }).click();
    await page.getByRole("option", { name: "In progress", exact: true }).click();
    await expect
      .element(full().getByRole("alert"))
      .toHaveTextContent("invalid: the workflow does not allow moving from s-todo to s-doing");
    await expect.element(full().getByRole("combobox", { name: "Status: To do" })).toBeInTheDocument();
    await expect.element(full().getByRole("status", { name: "Loading" })).not.toBeInTheDocument();
  });

  it("disables the statuses the workflow's allow-list forbids from the current one", async () => {
    const shell = seed();
    await open();
    await full().getByRole("combobox", { name: "Status: To do" }).click();
    await expect.element(page.getByRole("option", { name: "Done", exact: true })).toHaveAttribute(
      "aria-disabled",
      "true",
    );
    await expect
      .element(page.getByRole("option", { name: "In progress", exact: true }))
      .not.toHaveAttribute("aria-disabled", "true");
    expect(commandsOf(shell, "set_status")).toEqual([]);
  });

  it("shows a placeholder for a row without a status, which opens the editor", async () => {
    const shell = seed();
    shell.state.items[1]!.status = null;
    await open();
    await bare().getByRole("combobox", { name: "Status: No status" }).click();
    await expect.element(page.getByRole("option", { name: "To do", exact: true })).toBeInTheDocument();
  });
});

describe("the width of the status cell", () => {
  const LONG = "A status whose name is far longer than the 136 px the column has for it";

  async function openWide() {
    const shell = seed();
    await page.viewport(1280, 800);
    shell.state.items.push(
      Object.assign(node("i3", "task", "KEEL-3", "Doing row"), { status: DOING }),
      Object.assign(node("i4", "task", "KEEL-4", "Done row"), { status: DONE }),
    );
    await open();
    await expect.element(page.getByRole("button", { name: "Done row" })).toBeInTheDocument();
    await document.fonts.ready;
    return shell;
  }

  const nameOf = (row: string) =>
    page
      .getByRole("row", { name: new RegExp(row) })
      .element()
      .querySelector("[aria-label^='Status:'] span.truncate") as HTMLElement;

  afterEach(async () => {
    await page.viewport(640, 480);
  });

  it("shows the names of the statuses in full at 1280 px with the start date column shown", async () => {
    await openWide();
    for (const [row, name] of [
      ["KEEL-1", "To do"],
      ["KEEL-3", "In progress"],
      ["KEEL-4", "Done"],
    ] as const) {
      const text = nameOf(row);
      expect(text.textContent).toBe(name);
      expect(text.scrollWidth, name).toBeLessThanOrEqual(text.clientWidth);
    }
  });

  it("starts the status where the column name above it starts, inside the padding of its button", async () => {
    await openWide();
    const header = page.getByRole("columnheader", { name: /Status/ }).element();
    const range = document.createRange();
    range.selectNodeContents(header.querySelector("button") as HTMLElement);
    const headerLeft = range.getBoundingClientRect().left;
    const button = page
      .getByRole("row", { name: /KEEL-1/ })
      .element()
      .querySelector("[aria-label^='Status:']") as HTMLElement;
    const mark = button.querySelector("[data-slot=status-mark]") as SVGElement;
    expect(Math.abs(mark.getBoundingClientRect().left - headerLeft)).toBeLessThanOrEqual(2);
    expect(mark.getBoundingClientRect().left - button.getBoundingClientRect().left).toBeGreaterThanOrEqual(4);
    const text = nameOf("KEEL-1").getBoundingClientRect();
    expect(button.getBoundingClientRect().right - text.right).toBeGreaterThanOrEqual(4);
  });

  it("starts the due date chip at the left edge of its cell", async () => {
    await openWide();
    const chip = full().element().querySelector("[aria-label^='Due date:']") as HTMLElement;
    const cell = chip.closest("[role=cell]") as HTMLElement;
    expect(chip.getBoundingClientRect().left).toBe(cell.getBoundingClientRect().left);
  });

  it("ends a name longer than the column in an ellipsis, inside the column", async () => {
    const shell = seed();
    await page.viewport(1280, 800);
    shell.state.workflows[0]!.statuses[0]!.name = LONG;
    await open();
    await document.fonts.ready;
    const text = nameOf("KEEL-1");
    expect(text.textContent).toBe(LONG);
    expect(text.scrollWidth).toBeGreaterThan(text.clientWidth);
    expect(getComputedStyle(text).textOverflow).toBe("ellipsis");
    const row = page.getByRole("row", { name: /KEEL-1/ }).element();
    const button = text.closest("button") as HTMLElement;
    const cell = button.closest("[role=cell]") as HTMLElement;
    const next = cell.nextElementSibling as HTMLElement;
    expect(button.getBoundingClientRect().right).toBeLessThanOrEqual(
      next.getBoundingClientRect().left,
    );
    expect(row.scrollWidth).toBeLessThanOrEqual(row.clientWidth);
  });
});

describe("the priority cell", () => {
  it("shows the priority as a mark alone, named by its level, and a row without one as the empty mark", async () => {
    seed();
    await open();
    const mark = full().getByRole("img", { name: "Medium priority", exact: true });
    await expect.element(mark).toBeInTheDocument();
    expect(mark.element().querySelectorAll("[data-filled=true]")).toHaveLength(2);
    expect(full().element().textContent).not.toContain("Medium");
    const none = bare().getByRole("img", { name: "No priority", exact: true });
    await expect.element(none).toBeInTheDocument();
    expect(none.element().querySelectorAll("[data-filled=true]")).toHaveLength(0);
  });

  it("sends update_item with the priority, shows a spinner meanwhile and the new one after the refetch", async () => {
    const shell = seed();
    await open();
    const release = hold(shell, "update_item");
    await full().getByRole("combobox", { name: "Priority: Medium" }).click();
    await page.getByRole("option", { name: "Urgent", exact: true }).click();
    await expect.element(full().getByRole("status", { name: "Loading" })).toBeInTheDocument();
    expect(commandsOf(shell, "update_item")).toEqual([
      { type: "update_item", id: "i1", priority: { type: "set", value: "urgent" } },
    ]);
    release();
    await expect
      .element(full().getByRole("combobox", { name: "Priority: Urgent" }))
      .toBeInTheDocument();
  });

  it("clears the priority with the clear form of the patch", async () => {
    const shell = seed();
    await open();
    await full().getByRole("combobox", { name: "Priority: Medium" }).click();
    await page.getByRole("option", { name: "No priority", exact: true }).click();
    await expect
      .element(full().getByRole("combobox", { name: "Priority: No priority" }))
      .toBeInTheDocument();
    expect(commandsOf(shell, "update_item")).toEqual([
      { type: "update_item", id: "i1", priority: { type: "clear" } },
    ]);
  });

  it("restores the old priority and shows the core's message when the edit is refused", async () => {
    const shell = seed();
    await open();
    refuseNext(shell, "update_item", "invalid: the priority cannot be changed");
    await full().getByRole("combobox", { name: "Priority: Medium" }).click();
    await page.getByRole("option", { name: "Urgent", exact: true }).click();
    await expect
      .element(full().getByRole("alert"))
      .toHaveTextContent("invalid: the priority cannot be changed");
    await expect
      .element(full().getByRole("combobox", { name: "Priority: Medium" }))
      .toBeInTheDocument();
  });

  it("shows a placeholder for a row without a priority, which opens the editor", async () => {
    seed();
    await open();
    await bare().getByRole("combobox", { name: "Priority: No priority" }).click();
    await expect.element(page.getByRole("option", { name: "High", exact: true })).toBeInTheDocument();
  });
});

describe("the assignees cell", () => {
  it("sends set_assignees with the whole list, shows a spinner meanwhile and the new list after the refetch", async () => {
    const shell = seed();
    await open();
    const release = hold(shell, "set_assignees");
    await full().getByRole("button", { name: "Assignees: Ada Lovelace" }).click();
    await expect
      .element(page.getByRole("option", { name: "Gone Person" }))
      .not.toBeInTheDocument();
    await page.getByRole("option", { name: "Bob Builder", exact: true }).click();
    await expect.element(full().getByRole("status", { name: "Loading" })).toBeInTheDocument();
    expect(commandsOf(shell, "set_assignees")).toEqual([
      { type: "set_assignees", id: "i1", persons: ["u1", "u2"] },
    ]);
    release();
    await expect
      .element(full().getByRole("button", { name: "Assignees: Ada Lovelace, Bob Builder" }))
      .toBeInTheDocument();
  });

  it("stays closed after the command is answered, until the refetch has brought the row", async () => {
    const shell = seed();
    await open();
    await full().getByRole("button", { name: "Assignees: Ada Lovelace" }).click();
    // The command is answered at once; the refetch that follows it is held open.
    let release: () => void = () => {};
    shell.state.gates.set(
      "core_query:items",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    const before = shell.callsOf("core_query:items").length;
    await page.getByRole("option", { name: "Bob Builder", exact: true }).click();
    await expect.poll(() => commandsOf(shell, "set_assignees")).toHaveLength(1);
    await expect.poll(() => shell.callsOf("core_query:items").length).toBeGreaterThan(before);
    await settle();

    await expect.element(full().getByRole("status", { name: "Loading" })).toBeInTheDocument();
    await full().getByRole("button", { name: "Assignees: Ada Lovelace" }).click();
    await settle();
    expect(page.getByRole("combobox", { name: "Add assignee" }).elements()).toEqual([]);

    release();
    await expect
      .element(full().getByRole("button", { name: "Assignees: Ada Lovelace, Bob Builder" }))
      .toBeInTheDocument();
    await expect.element(full().getByRole("status", { name: "Loading" })).not.toBeInTheDocument();
    await full().getByRole("button", { name: "Assignees: Ada Lovelace, Bob Builder" }).click();
    await expect.element(page.getByRole("combobox", { name: "Add assignee" })).toBeInTheDocument();
    expect(commandsOf(shell, "set_assignees")).toHaveLength(1);
  });

  it("is no longer pending once the row has changed only in updated_at", async () => {
    const shell = seed();
    await open();
    await full().getByRole("button", { name: "Assignees: Ada Lovelace" }).click();
    let release: () => void = () => {};
    shell.state.gates.set(
      "core_query:items",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    const before = shell.callsOf("core_query:items").length;
    await page.getByRole("option", { name: "Bob Builder", exact: true }).click();
    await expect.poll(() => commandsOf(shell, "set_assignees")).toHaveLength(1);
    await expect.poll(() => shell.callsOf("core_query:items").length).toBeGreaterThan(before);
    await expect.element(full().getByRole("status", { name: "Loading" })).toBeInTheDocument();

    // The row the refetch brings holds the people it held when the change was sent, as another
    // client's later edit leaves it; only its updated_at has moved.
    const item = shell.state.items[0];
    expect(item.audit.updated_at).toBeGreaterThan(0);
    item.assignees = ["u1"];
    release();
    await expect.element(full().getByRole("status", { name: "Loading" })).not.toBeInTheDocument();
    await expect
      .element(full().getByRole("button", { name: "Assignees: Ada Lovelace" }))
      .toBeInTheDocument();
  });

  it("restores the old assignees and shows the core's message when the edit is refused", async () => {
    const shell = seed();
    await open();
    refuseNext(shell, "set_assignees", "invalid: the person is deleted");
    await full().getByRole("button", { name: "Assignees: Ada Lovelace" }).click();
    await page.getByRole("option", { name: "Bob Builder", exact: true }).click();
    await expect.element(full().getByRole("alert")).toHaveTextContent("invalid: the person is deleted");
    await expect
      .element(full().getByRole("button", { name: "Assignees: Ada Lovelace" }))
      .toBeInTheDocument();
  });

  it("shows a placeholder for a row without assignees, which opens the editor", async () => {
    seed();
    await open();
    await bare().getByRole("button", { name: "Assignees: No assignees" }).click();
    await expect.element(page.getByRole("option", { name: "Ada Lovelace", exact: true })).toBeInTheDocument();
  });
});

describe("the due date cell", () => {
  it("sends update_item with the day, shows a spinner meanwhile and the new day after the refetch", async () => {
    // The calendar opens on the due date's month, but the day is pinned for the second row's.
    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime(new Date(2026, 5, 10, 12));
    const shell = seed();
    await open();
    const release = hold(shell, "update_item");
    await full().getByRole("button", { name: "Due date: Apr 2, 2026" }).click();
    await page.getByRole("button", { name: /April 15th, 2026/ }).click();
    await expect.element(full().getByRole("status", { name: "Loading" })).toBeInTheDocument();
    expect(commandsOf(shell, "update_item")).toEqual([
      { type: "update_item", id: "i1", due_date: { type: "set", value: "2026-04-15" } },
    ]);
    release();
    await expect
      .element(full().getByRole("button", { name: "Due date: Apr 15, 2026" }))
      .toBeInTheDocument();
  });

  it("clears the due date with the clear form of the patch", async () => {
    const shell = seed();
    await open();
    await full().getByRole("button", { name: "Due date: Apr 2, 2026" }).click();
    await page.getByRole("button", { name: "Clear due date" }).click();
    await expect
      .element(full().getByRole("button", { name: "Due date: No due date" }))
      .toBeInTheDocument();
    expect(commandsOf(shell, "update_item")).toEqual([
      { type: "update_item", id: "i1", due_date: { type: "clear" } },
    ]);
  });

  it("restores the old date and shows the core's message when the edit is refused", async () => {
    const shell = seed();
    await open();
    refuseNext(shell, "update_item", "invalid: the due date is before the start date");
    await full().getByRole("button", { name: "Due date: Apr 2, 2026" }).click();
    await page.getByRole("button", { name: "Clear due date" }).click();
    await expect
      .element(full().getByRole("alert"))
      .toHaveTextContent("invalid: the due date is before the start date");
    await expect
      .element(full().getByRole("button", { name: "Due date: Apr 2, 2026" }))
      .toBeInTheDocument();
  });

  it("shows a placeholder for a row without a due date, which opens the calendar", async () => {
    seed();
    await open();
    await bare().getByRole("button", { name: "Due date: No due date" }).click();
    await expect.element(page.getByRole("grid")).toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Clear due date" })).not.toBeInTheDocument();
  });
});

describe("in a read-only workspace", () => {
  it("disables the status, priority and due date cells, keeps their values readable and does not open their editors", async () => {
    const shell = seed();
    await open({ readOnly: true });
    const cells = [
      full().getByRole("combobox", { name: "Status: To do" }),
      full().getByRole("combobox", { name: "Priority: Medium" }),
      full().getByRole("button", { name: "Due date: Apr 2, 2026" }),
    ];
    for (const cell of cells) {
      await expect.element(cell).toBeDisabled();
      await expect.element(cell).toBeVisible();
      (cell.element() as HTMLElement).click();
    }
    await settle();
    expect(page.getByRole("option").elements()).toEqual([]);
    expect(page.getByRole("grid").elements()).toEqual([]);
    expect(shell.callsOf("core_execute")).toEqual([]);
  });

  it("does not open the assignee cell, and keeps its value readable", async () => {
    const shell = seed();
    await open({ readOnly: true });
    const cell = full().getByRole("button", { name: "Assignees: Ada Lovelace" });
    await expect.element(cell).toBeDisabled();
    await expect.element(cell).toBeVisible();
    (cell.element() as HTMLElement).click();
    await settle();
    expect(page.getByRole("combobox", { name: "Add assignee" }).elements()).toEqual([]);
    expect(page.getByRole("option").elements()).toEqual([]);
    expect(shell.callsOf("core_execute")).toEqual([]);
  });

  it("disables the row context menu's edit actions, which therefore open no editor", async () => {
    const shell = seed();
    await open({ readOnly: true });
    await full().getByText("KEEL-1", { exact: true }).click({ button: "right" });
    for (const action of [
      "Change status",
      "Change priority",
      "Change assignees",
      "Change due date",
    ]) {
      const item = page.getByRole("menuitem", { name: action, exact: true });
      await expect.element(item).toHaveAttribute("aria-disabled", "true");
      (item.element() as HTMLElement).click();
    }
    await settle();
    expect(page.getByRole("option").elements()).toEqual([]);
    expect(page.getByRole("grid").elements()).toEqual([]);
    expect(page.getByRole("combobox", { name: "Add assignee" }).elements()).toEqual([]);
    expect(shell.callsOf("core_execute")).toEqual([]);
  });

  it("enables the row context menu's edit actions in a writable workspace", async () => {
    seed();
    await open();
    await full().getByText("KEEL-1", { exact: true }).click({ button: "right" });
    for (const action of [
      "Change status",
      "Change priority",
      "Change assignees",
      "Change due date",
    ]) {
      await expect
        .element(page.getByRole("menuitem", { name: action, exact: true }))
        .not.toHaveAttribute("aria-disabled", "true");
    }
  });

  it("keeps the cells enabled, and opens the assignee cell, for a writable workspace", async () => {
    seed();
    await open();
    await full().getByRole("button", { name: "Assignees: Ada Lovelace" }).click();
    await expect.element(page.getByRole("combobox", { name: "Add assignee" })).toBeEnabled();
    await userEvent.keyboard("{Escape}");
    await expect.element(full().getByRole("combobox", { name: "Status: To do" })).toBeEnabled();
    await expect.element(full().getByRole("combobox", { name: "Priority: Medium" })).toBeEnabled();
    await expect
      .element(full().getByRole("button", { name: "Due date: Apr 2, 2026" }))
      .toBeEnabled();
  });
});

describe("opening the item from a row", () => {
  it("is not done by opening a cell editor or choosing in it, and still is by a click elsewhere in the row", async () => {
    seed();
    const onOpenItem = await open();
    await full().getByRole("combobox", { name: "Status: To do" }).click();
    await page.getByRole("option", { name: "In progress", exact: true }).click();
    await expect
      .element(full().getByRole("combobox", { name: "Status: In progress" }))
      .toBeInTheDocument();
    await full().getByRole("button", { name: "Assignees: Ada Lovelace" }).click();
    await page.getByRole("option", { name: "Bob Builder", exact: true }).click();
    await expect
      .element(full().getByRole("button", { name: "Assignees: Ada Lovelace, Bob Builder" }))
      .toBeInTheDocument();
    expect(onOpenItem).not.toHaveBeenCalled();

    await full().getByText("KEEL-1", { exact: true }).click();
    expect(onOpenItem).toHaveBeenCalledExactlyOnceWith("i1");
  });
});

describe("the row context menu", () => {
  async function chooseAction(row: ReturnType<typeof full>, action: string) {
    await row.getByText("KEEL-1", { exact: true }).click({ button: "right" });
    await page.getByRole("menuitem", { name: action, exact: true }).click();
  }

  it("offers the four actions", async () => {
    seed();
    await open();
    await full().getByText("KEEL-1", { exact: true }).click({ button: "right" });
    for (const action of [
      "Change status",
      "Change priority",
      "Change assignees",
      "Change due date",
    ]) {
      await expect.element(page.getByRole("menuitem", { name: action, exact: true })).toBeInTheDocument();
    }
  });

  it("opens the status editor, which sends set_status", async () => {
    const shell = seed();
    const onOpenItem = await open();
    await chooseAction(full(), "Change status");
    await page.getByRole("option", { name: "In progress", exact: true }).click();
    await expect
      .element(full().getByRole("combobox", { name: "Status: In progress" }))
      .toBeInTheDocument();
    expect(commandsOf(shell, "set_status")).toEqual([
      { type: "set_status", id: "i1", status: DOING },
    ]);
    expect(onOpenItem).not.toHaveBeenCalled();
  });

  it("opens the priority editor, which sends update_item", async () => {
    const shell = seed();
    await open();
    await chooseAction(full(), "Change priority");
    await page.getByRole("option", { name: "High", exact: true }).click();
    await expect
      .element(full().getByRole("combobox", { name: "Priority: High" }))
      .toBeInTheDocument();
    expect(commandsOf(shell, "update_item")).toEqual([
      { type: "update_item", id: "i1", priority: { type: "set", value: "high" } },
    ]);
  });

  it("opens the assignee editor, which sends set_assignees", async () => {
    const shell = seed();
    await open();
    await chooseAction(full(), "Change assignees");
    await page.getByRole("option", { name: "Bob Builder", exact: true }).click();
    await expect
      .element(full().getByRole("button", { name: "Assignees: Ada Lovelace, Bob Builder" }))
      .toBeInTheDocument();
    expect(commandsOf(shell, "set_assignees")).toEqual([
      { type: "set_assignees", id: "i1", persons: ["u1", "u2"] },
    ]);
  });

  it("opens the due date editor, which sends update_item", async () => {
    const shell = seed();
    await open();
    await chooseAction(full(), "Change due date");
    await page.getByRole("button", { name: "Clear due date" }).click();
    await expect
      .element(full().getByRole("button", { name: "Due date: No due date" }))
      .toBeInTheDocument();
    expect(commandsOf(shell, "update_item")).toEqual([
      { type: "update_item", id: "i1", due_date: { type: "clear" } },
    ]);
  });
});

describe("a keyboard user", () => {
  it("opens a cell editor with the keyboard and chooses with it", async () => {
    const shell = seed();
    await open();
    full().getByRole("combobox", { name: "Priority: Medium" }).element().focus();
    await userEvent.keyboard("{Enter}");
    await page.getByRole("option", { name: "Low", exact: true }).click();
    await expect
      .element(full().getByRole("combobox", { name: "Priority: Low" }))
      .toBeInTheDocument();
    expect(commandsOf(shell, "update_item")).toEqual([
      { type: "update_item", id: "i1", priority: { type: "set", value: "low" } },
    ]);
  });
});
