import { clearMocks } from "@tauri-apps/api/mocks";
import { useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import type { FieldDef_Serialize, FieldType } from "@/lib/bindings.gen";
import { WORKSPACE_INFO_KEY } from "@/lib/use-core";
import { installMatchMedia } from "@/test/match-media";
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
import { CreateItemDialog } from "./create-item-dialog";

type Shell = ReturnType<typeof installMockCore>;

const TODO = "s-todo";
const DOING = "s-doing";
const audit = { created_at: 0, created_by: PERSON, updated_at: 0, updated_by: PERSON };

function field(
  id: string,
  name: string,
  fieldType: FieldType,
  options: string[] = [],
): FieldDef_Serialize {
  return {
    id,
    name,
    field_type: fieldType,
    options: options.map((option, index) => ({
      id: `${id}-o${index + 1}`,
      name: option,
      rank: String(index + 1),
      tombstone: null,
    })),
    required: true,
    audit,
    tombstone: null,
  };
}

/** A shell with the project `p1` (an epic `e1`, a task `t1` and a subtask `s1` under it) and two statuses. */
function seed(options: { tasks?: boolean } = {}): Shell {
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
  shell.state.people.push(person("u1", "Ada Lovelace"), person("u2", "Gone Person", true));
  shell.state.items.push(node("e1", "epic", "KEEL-1", "Epic one"));
  if (options.tasks !== false) {
    shell.state.items.push(node("t1", "task", "KEEL-2", "Task one"));
    shell.state.items.push(node("s1", "subtask", "KEEL-3", "Subtask one"));
  }
  return shell;
}

async function open(initialTitle?: string, initialStatus?: string) {
  const onOpenChange = vi.fn();
  await renderWithCore(
    <CreateItemDialog
      initialStatus={initialStatus}
      initialTitle={initialTitle}
      onOpenChange={onOpenChange}
      open
      projectId="p1"
    />,
  );
  await expect.element(page.getByRole("textbox", { name: "Title", exact: true })).toBeInTheDocument();
  return onOpenChange;
}

/** The chip of a property, whatever value it shows: its name is "Property: value". */
function chip(property: string) {
  return page.getByRole("combobox", { name: new RegExp(`^${property}: `) });
}

/** The chip of a date property, which opens a calendar. */
function dateChip(property: string) {
  return page.getByRole("button", { name: new RegExp(`^${property}: `) });
}

async function choose(property: string, option: string) {
  await chip(property).click();
  await page.getByRole("option", { name: option, exact: true }).click();
}

async function parentOptions(): Promise<string[]> {
  await chip("Parent").click();
  return openedOptions("Parent");
}

/** The list a chip has open, or `null` while it has none: a chip names its list in `aria-controls` only while it is open. */
function listOf(property: string): Element | null {
  const id = chip(property).element().getAttribute("aria-controls");
  return id === null ? null : document.getElementById(id);
}

/**
 * The names of the options of the list a chip has open. Another chooser's list can still be on the
 * page (the one that was just closed, or the one that stays mounted hidden), and a list opens a
 * moment after the click that opened it, so the list is the one the chip names.
 */
function listedOptions(property: string): string[] {
  const list = listOf(property);
  return [...(list?.querySelectorAll("[role=option]") ?? [])].map((option) =>
    (option.textContent ?? "").trim(),
  );
}

/** Waits for the chip's list to be open, then reads its options. */
async function openedOptions(property: string): Promise<string[]> {
  await expect.poll(() => listOf(property)).not.toBeNull();
  return listedOptions(property);
}

function parentKindsAsked(shell: Shell): unknown[] {
  return shell.callsOf("core_query:items").map((call) => {
    const query = (call.payload as { query: { filter: { value: { value: { kinds?: string[] } }[] } } })
      .query;
    return query.filter.value[1]?.value.kinds;
  });
}

function errorAt(label: string): string | null {
  for (const element of document.querySelectorAll("[data-slot=field]")) {
    if (element.querySelector("[data-slot=field-label]")?.textContent === label) {
      return element.querySelector("[data-slot=field-error]")?.textContent ?? null;
    }
  }
  return null;
}

/** Waits out the exit transition of a dialog, so that a dialog that was dismissed is gone. */
function settled(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 400));
}

beforeEach(() => {
  installMatchMedia(false);
});

afterEach(async () => {
  await cleanup();
  clearMocks();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

describe("the allowed parents", () => {
  it("offers the project or an epic for a task", async () => {
    const shell = seed();
    await open();
    expect(await parentOptions()).toEqual(["KEEL Keel", "KEEL-1 Epic one"]);
    expect(parentKindsAsked(shell)).toEqual([["epic"]]);
  });

  it("offers only the project for an epic, and reads no other parents", async () => {
    const shell = seed();
    await open();
    await choose("Kind", "Epic");
    expect(await parentOptions()).toEqual(["KEEL Keel"]);
    expect(parentKindsAsked(shell).at(-1)).toEqual(["epic"]);
    expect(parentKindsAsked(shell)).not.toContainEqual([]);
  });

  it("offers only the tasks for a subtask", async () => {
    const shell = seed();
    await open();
    await choose("Kind", "Subtask");
    expect(await parentOptions()).toEqual(["KEEL-2 Task one"]);
    expect(parentKindsAsked(shell).at(-1)).toEqual(["task"]);
  });

  it("explains why a subtask has no parent when the project has no task", async () => {
    seed({ tasks: false });
    await open();
    await choose("Kind", "Subtask");
    await expect.element(page.getByText(/this project has no task yet/)).toBeInTheDocument();
    await expect.element(chip("Parent")).not.toBeInTheDocument();
  });
});

describe("creating an item", () => {
  it("sends the chosen kind, parent, status, priority, assignees, dates and required field values", async () => {
    // The calendars open on the current month: pin the day so the test does not depend on it.
    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime(new Date(2026, 5, 10, 12));
    const shell = seed();
    shell.state.fields.push(
      field("f1", "Notes", "text"),
      field("f2", "Estimate", "number"),
      field("f3", "Component", "single_select", ["Core", "UI"]),
      field("f4", "Reviewed", "checkbox"),
    );
    const onOpenChange = await open();
    await page.getByRole("textbox", { name: "Title", exact: true }).fill("Write the docs");
    await choose("Parent", "KEEL-1 Epic one");
    await choose("Status", "In progress");
    await choose("Priority", "High");
    await chip("Assignees").click();
    await page.getByRole("option", { name: "Ada Lovelace", exact: true }).click();
    // The list of a multiple choice stays open, and keeps the rest of the page out of reach.
    await userEvent.keyboard("{Escape}");
    await dateChip("Start date").click();
    await page.getByRole("button", { name: /June 15th, 2026/ }).click();
    // The start-date calendar can still be leaving the page when the due-date one opens.
    await expect.element(page.getByRole("grid")).not.toBeInTheDocument();
    await dateChip("Due date").click();
    await page.getByRole("button", { name: /June 20th, 2026/ }).click();
    await page.getByRole("textbox", { name: "Notes", exact: true }).fill("Remember the index");
    await page.getByRole("textbox", { name: "Estimate", exact: true }).fill("3");
    await page.getByRole("combobox", { name: "Component", exact: true }).click();
    await page.getByRole("option", { name: "UI", exact: true }).click();
    await page.getByRole("button", { name: "Create item" }).click();

    await expect.poll(() => shell.callsOf("core_execute:create_item").length).toBe(1);
    expect((shell.callsOf("core_execute:create_item")[0]?.payload as { command: unknown }).command).toEqual({
      type: "create_item",
      kind: "task",
      parent: "e1",
      title: "Write the docs",
      status: DOING,
      priority: "high",
      assignees: ["u1"],
      start_date: "2026-06-15",
      due_date: "2026-06-20",
      fields: { f1: "Remember the index", f2: 3, f3: "f3-o2", f4: false },
    });
    await vi.waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false));
  });

  it("starts in the workflow's initial status under the project, with nothing else set", async () => {
    const shell = seed();
    await open("From the quick add");
    await expect
      .element(page.getByRole("textbox", { name: "Title", exact: true }))
      .toHaveValue("From the quick add");
    await page.getByRole("button", { name: "Create item" }).click();
    await expect.poll(() => shell.callsOf("core_execute:create_item").length).toBe(1);
    expect((shell.callsOf("core_execute:create_item")[0]?.payload as { command: unknown }).command).toEqual({
      type: "create_item",
      kind: "task",
      parent: "p1",
      title: "From the quick add",
      status: TODO,
    });
  });

  it("starts in the status it was given instead of the workflow's initial one", async () => {
    const shell = seed();
    await open("From a column", DOING);
    await page.getByRole("button", { name: "Create item" }).click();
    await expect.poll(() => shell.callsOf("core_execute:create_item").length).toBe(1);
    expect(
      (shell.callsOf("core_execute:create_item")[0]?.payload as { command: { status: string } }).command
        .status,
    ).toBe(DOING);
  });

  it("falls back to the initial status when the one it was given is not in the workflow", async () => {
    const shell = seed();
    await open("From a column", "s-gone");
    await page.getByRole("button", { name: "Create item" }).click();
    await expect.poll(() => shell.callsOf("core_execute:create_item").length).toBe(1);
    expect(
      (shell.callsOf("core_execute:create_item")[0]?.payload as { command: { status: string } }).command
        .status,
    ).toBe(TODO);
  });

  it("blocks the submit for a required field left empty, and sends nothing", async () => {
    const shell = seed();
    shell.state.fields.push(field("f3", "Component", "single_select", ["Core", "UI"]));
    const onOpenChange = await open("Needs a component");
    await page.getByRole("button", { name: "Create item" }).click();
    await expect.poll(() => errorAt("Component")).toBe("Component is required.");
    expect(shell.callsOf("core_execute")).toEqual([]);
    expect(onOpenChange).not.toHaveBeenCalled();
  });

  it("blocks the submit for an empty title", async () => {
    const shell = seed();
    await open();
    await page.getByRole("button", { name: "Create item" }).click();
    await expect.poll(() => errorAt("Title")).toBe("Enter a title.");
    expect(shell.callsOf("core_execute")).toEqual([]);
  });

  it("blocks the submit for a subtask without a parent", async () => {
    const shell = seed();
    shell.state.items.push(node("t2", "task", "KEEL-4", "Task two"));
    await open("A subtask");
    await choose("Kind", "Subtask");
    await page.getByRole("button", { name: "Create item" }).click();
    await expect.element(page.getByRole("alert")).toHaveTextContent("Choose a parent.");
    await expect.element(chip("Parent")).toHaveAttribute("aria-invalid", "true");
    await expect.element(chip("Parent")).toHaveAccessibleDescription("Choose a parent.");
    expect(shell.callsOf("core_execute")).toEqual([]);
  });

  it("clears the error at the title, at the parent and at a required field once each is edited", async () => {
    const shell = seed();
    shell.state.fields.push(field("f3", "Component", "single_select", ["Core", "UI"]));
    shell.state.items.push(node("t2", "task", "KEEL-4", "Task two"));
    await open();
    await choose("Kind", "Subtask");
    await page.getByRole("button", { name: "Create item" }).click();
    await expect.poll(() => errorAt("Title")).toBe("Enter a title.");
    await expect.poll(() => errorAt("Component")).toBe("Component is required.");
    await expect.element(chip("Parent")).toHaveAttribute("aria-invalid", "true");
    const title = page.getByRole("textbox", { name: "Title", exact: true });
    await expect.element(title).toHaveAttribute("aria-invalid", "true");

    await title.fill("A subtask");
    await expect.poll(() => errorAt("Title") ?? "").toBe("");
    await expect.element(title).not.toHaveAttribute("aria-invalid", "true");
    expect(errorAt("Component")).toBe("Component is required.");

    await choose("Parent", "KEEL-2 Task one");
    await expect.element(chip("Parent")).not.toHaveAttribute("aria-invalid", "true");
    expect(page.getByText("Choose a parent.", { exact: true }).elements()).toHaveLength(0);

    const component = page.getByRole("combobox", { name: "Component", exact: true });
    await expect.element(component).toHaveAttribute("aria-invalid", "true");
    await component.click();
    await page.getByRole("option", { name: "UI", exact: true }).click();
    await expect.poll(() => errorAt("Component") ?? "").toBe("");
    await expect.element(component).not.toHaveAttribute("aria-invalid", "true");
    expect(shell.callsOf("core_execute")).toEqual([]);
  });

  it("shows a validation error of the core at the required field it names", async () => {
    const shell = seed();
    shell.state.fields.push(field("f1", "Notes", "text"));
    shell.state.failNext.set(
      "core_execute:create_item",
      refuse({ kind: "validation", message: "field f1 is required and needs a value" }),
    );
    await open("With notes");
    await page.getByRole("textbox", { name: "Notes", exact: true }).fill("x");
    await page.getByRole("button", { name: "Create item" }).click();
    await expect.poll(() => errorAt("Notes")).toBe("field f1 is required and needs a value");
    expect(errorAt("Title")).toBeNull();
  });

  it("shows a validation error of the core about the title at the title", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:create_item",
      refuse({ kind: "validation", message: "the title is empty" }),
    );
    await open("   x");
    await page.getByRole("button", { name: "Create item" }).click();
    await expect.poll(() => errorAt("Title")).toBe("the title is empty");
  });

  it("sends the create again after a refusal at the title once the title is changed", async () => {
    const shell = seed();
    const message = "invalid: the title is empty";
    shell.state.failNext.set("core_execute:create_item", refuse({ kind: "validation", message }));
    const onOpenChange = await open("   x");
    const title = page.getByRole("textbox", { name: "Title", exact: true });
    await page.getByRole("button", { name: "Create item" }).click();
    await expect.poll(() => errorAt("Title")).toBe(message);
    await expect.element(title).toHaveAttribute("aria-invalid", "true");
    await expect.element(title).toHaveAccessibleDescription(message);

    await title.fill("A real title");
    await page.getByRole("button", { name: "Create item" }).click();
    await expect.poll(() => shell.callsOf("core_execute:create_item")).toHaveLength(2);
    await vi.waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false));
  });

  it("sends the create again with the same input and shows the refusal again", async () => {
    const shell = seed();
    const message = "invalid: the title is empty";
    const refusal = refuse({ kind: "validation", message });
    shell.state.failNext.set("core_execute:create_item", refusal);
    await open("   x");
    await page.getByRole("button", { name: "Create item" }).click();
    await expect.poll(() => errorAt("Title")).toBe(message);

    shell.state.failNext.set("core_execute:create_item", refusal);
    await page.getByRole("button", { name: "Create item" }).click();
    await expect.poll(() => shell.callsOf("core_execute:create_item")).toHaveLength(2);
    await expect.poll(() => errorAt("Title")).toBe(message);
    await expect
      .element(page.getByRole("textbox", { name: "Title", exact: true }))
      .toHaveAttribute("aria-invalid", "true");
  });

  it("sends the create again after a refusal at a required field once it is changed", async () => {
    const shell = seed();
    shell.state.fields.push(field("f1", "Notes", "text"));
    const message = "invalid: field f1 is required and needs a value";
    shell.state.failNext.set("core_execute:create_item", refuse({ kind: "validation", message }));
    const onOpenChange = await open("With notes");
    const notes = page.getByRole("textbox", { name: "Notes", exact: true });
    await notes.fill("x");
    await page.getByRole("button", { name: "Create item" }).click();
    await expect.poll(() => errorAt("Notes")).toBe(message);
    await expect.element(notes).toHaveAttribute("aria-invalid", "true");
    await expect.element(notes).toHaveAccessibleDescription(message);

    await notes.fill("y");
    await page.getByRole("button", { name: "Create item" }).click();
    await expect.poll(() => shell.callsOf("core_execute:create_item")).toHaveLength(2);
    await vi.waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false));
  });

  it("sends the create once a missing title is entered after the form blocked the submit", async () => {
    const shell = seed();
    const onOpenChange = await open();
    await page.getByRole("button", { name: "Create item" }).click();
    await expect.poll(() => errorAt("Title")).toBe("Enter a title.");

    await page.getByRole("textbox", { name: "Title", exact: true }).fill("Now it has one");
    await page.getByRole("button", { name: "Create item" }).click();
    await expect.poll(() => shell.callsOf("core_execute:create_item")).toHaveLength(1);
    await vi.waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false));
  });

  it("keeps the dialog and what was typed, and shows the message, when the create failed", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:create_item",
      refuse({ kind: "storage", message: "The workspace could not be written." }),
    );
    const onOpenChange = await open("Keep me");
    await page.getByRole("button", { name: "Create item" }).click();
    await expect
      .element(page.getByRole("alert"))
      .toHaveTextContent("The workspace could not be written.");
    await expect.element(page.getByRole("textbox", { name: "Title", exact: true })).toHaveValue("Keep me");
    expect(onOpenChange).not.toHaveBeenCalled();
  });
});

describe("loading and failing to load", () => {
  it("shows a pending state while the fields load", async () => {
    const shell = seed();
    let release: () => void = () => {};
    shell.state.gates.set(
      "core_query:list_fields",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderWithCore(<CreateItemDialog onOpenChange={vi.fn()} open projectId="p1" />);
    await expect.element(page.getByRole("status", { name: "Loading the form" })).toBeInTheDocument();
    await expect.element(page.getByRole("textbox", { name: "Title", exact: true })).toBeInTheDocument();
    expect(page.getByRole("group", { name: "Properties" }).elements()).toHaveLength(0);
    await expect.element(page.getByRole("button", { name: "Create item" })).toBeDisabled();
    release();
    await expect.element(chip("Kind")).toBeInTheDocument();
    await expect.element(page.getByRole("status", { name: "Loading the form" })).not.toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Create item" })).toBeEnabled();
  });

  it("shows a pending state while the parents load", async () => {
    const shell = seed();
    let release: () => void = () => {};
    shell.state.gates.set(
      "core_query:items",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await open();
    await expect.element(page.getByText(/Loading parents/)).toBeInTheDocument();
    release();
    await expect.element(chip("Parent")).toBeInTheDocument();
  });

  it("shows why the form could not load, and loads it on a retry", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_query:list_fields",
      refuse({ kind: "storage", message: "The fields could not be read." }),
    );
    await renderWithCore(<CreateItemDialog onOpenChange={vi.fn()} open projectId="p1" />);
    await expect.element(page.getByText("The fields could not be read.")).toBeInTheDocument();
    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(page.getByRole("textbox", { name: "Title", exact: true })).toBeInTheDocument();
  });
});

describe("typing while the form loads", () => {
  const QUERIES = [
    "core_query:get_project",
    "core_query:list_fields",
    "core_query:list_workflows",
    "core_query:list_people",
  ];

  /** Holds the four queries the form is built from, and returns what lets them answer. */
  function holdQueries(shell: Shell): () => void {
    const releases = QUERIES.map((key) => {
      let release: () => void = () => {};
      shell.state.gates.set(
        key,
        new Promise<void>((resolve) => {
          release = resolve;
        }),
      );
      return release;
    });
    return () => {
      for (const release of releases) release();
    };
  }

  const titleField = () => page.getByRole("textbox", { name: "Title", exact: true });

  it("keeps it in the same field, with the focus never leaving it, and creates the item with it", async () => {
    const shell = seed();
    const release = holdQueries(shell);
    const onOpenChange = vi.fn();
    await renderWithCore(<CreateItemDialog onOpenChange={onOpenChange} open projectId="p1" />);
    await expect.element(titleField()).toHaveFocus();
    const input = titleField().element();

    // Enter submits nothing and Space closes nothing while the form is not ready.
    await userEvent.keyboard("abc{Enter} def");
    expect(page.getByRole("status", { name: "Loading the form" }).elements()).toHaveLength(1);
    await expect.element(page.getByRole("dialog", { name: "New item", exact: true })).toBeInTheDocument();
    await expect.element(titleField()).toHaveValue("abc def");
    await expect.element(page.getByRole("button", { name: "Create item" })).toBeDisabled();
    expect(onOpenChange).not.toHaveBeenCalled();
    expect(shell.callsOf("core_execute")).toEqual([]);

    release();
    await expect.element(chip("Kind")).toBeInTheDocument();
    expect(titleField().element()).toBe(input);
    expect(document.activeElement).toBe(input);
    expect(errorAt("Title")).toBeNull();
    expect(shell.callsOf("core_execute")).toEqual([]);

    await userEvent.keyboard(" ghi");
    await expect.element(titleField()).toHaveValue("abc def ghi");
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => shell.callsOf("core_execute:create_item").length).toBe(1);
    expect((shell.callsOf("core_execute:create_item")[0]?.payload as { command: unknown }).command).toEqual({
      type: "create_item",
      kind: "task",
      parent: "p1",
      title: "abc def ghi",
      status: TODO,
    });
    await vi.waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false));
  });

  it("adds to a title the opener handed in, and does not replace what was typed once the form loads", async () => {
    const shell = seed();
    const release = holdQueries(shell);
    await renderWithCore(
      <CreateItemDialog initialTitle="From the quick add" onOpenChange={vi.fn()} open projectId="p1" />,
    );
    await expect.element(titleField()).toHaveFocus();
    await expect.element(titleField()).toHaveValue("From the quick add");
    await userEvent.keyboard("!");
    const typed = (titleField().element() as HTMLInputElement).value;
    expect(typed).toContain("From the quick add");
    expect(typed).toContain("!");

    release();
    await expect.element(chip("Kind")).toBeInTheDocument();
    await expect.element(titleField()).toHaveValue(typed);
    await expect.element(titleField()).toHaveFocus();
  });

  it("leaves the dialog closable with Escape and with its close button", async () => {
    const shell = seed();
    holdQueries(shell);
    const onOpenChange = vi.fn();
    await renderWithCore(<CreateItemDialog onOpenChange={onOpenChange} open projectId="p1" />);
    await expect.element(titleField()).toHaveFocus();
    await userEvent.keyboard("{Escape}");
    await vi.waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false));
    onOpenChange.mockClear();
    await page.getByRole("button", { name: "Close", exact: true }).click();
    await vi.waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false));
    expect(shell.callsOf("core_execute")).toEqual([]);
  });

  it("keeps what was typed for the retry when the first load fails", async () => {
    const shell = seed();
    let release: () => void = () => {};
    shell.state.gates.set(
      "core_query:list_fields",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    shell.state.failNext.set(
      "core_query:list_fields",
      refuse({ kind: "storage", message: "The fields could not be read." }),
    );
    await renderWithCore(<CreateItemDialog onOpenChange={vi.fn()} open projectId="p1" />);
    await expect.element(titleField()).toHaveFocus();
    await userEvent.keyboard("Kept for later");
    release();
    await expect.element(page.getByText("The fields could not be read.")).toBeInTheDocument();
    shell.state.gates.delete("core_query:list_fields");
    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(chip("Kind")).toBeInTheDocument();
    await expect.element(titleField()).toHaveValue("Kept for later");
    await expect.element(titleField()).toHaveFocus();
    expect(shell.callsOf("core_execute")).toEqual([]);
  });
});

describe("a refresh that fails while the form is open", () => {
  it.each([
    ["get_project"],
    ["list_fields"],
    ["list_workflows"],
    ["list_people"],
  ])("keeps the form and what was typed when %s fails, and retries from there", async (query) => {
    const shell = seed();
    await open("Typed title");
    await choose("Priority", "Urgent");

    shell.state.failNext.set(
      `core_query:${query}`,
      refuse({ kind: "storage", message: "The read failed." }),
    );
    await shell.emitChange();
    const dialog = page.getByRole("dialog", { name: "New item" });
    await expect.element(dialog.getByText("The read failed.")).toBeInTheDocument();
    await expect.element(page.getByRole("textbox", { name: "Title", exact: true })).toHaveValue("Typed title");
    await expect.element(chip("Priority")).toHaveAccessibleName("Priority: Urgent");

    await dialog.getByRole("button", { name: "Try again" }).click();
    await expect.element(dialog.getByText("The read failed.")).not.toBeInTheDocument();
    await expect.element(page.getByRole("textbox", { name: "Title", exact: true })).toHaveValue("Typed title");
    await page.getByRole("button", { name: "Create item" }).click();
    await expect.poll(() => shell.callsOf("core_execute:create_item").length).toBe(1);
    expect(
      (shell.callsOf("core_execute:create_item")[0]?.payload as { command: unknown }).command,
    ).toMatchObject({ title: "Typed title", priority: "urgent" });
  });

  it("still replaces the form with the error when the first load of the workflows fails", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_query:list_workflows",
      refuse({ kind: "storage", message: "The workflows could not be read." }),
    );
    await renderWithCore(<CreateItemDialog onOpenChange={vi.fn()} open projectId="p1" />);
    await expect.element(page.getByText("The workflows could not be read.")).toBeInTheDocument();
    expect(page.getByRole("textbox", { name: "Title", exact: true }).elements()).toHaveLength(0);
    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(page.getByRole("textbox", { name: "Title", exact: true })).toBeInTheDocument();
  });
});

describe("a preset kind and parent", () => {
  async function openPreset(initialKind: "task" | "subtask", initialParent: string) {
    await renderWithCore(
      <CreateItemDialog
        initialKind={initialKind}
        initialParent={initialParent}
        onOpenChange={vi.fn()}
        open
        projectId="p1"
      />,
    );
    await expect.element(page.getByRole("textbox", { name: "Title", exact: true })).toBeInTheDocument();
  }

  it("starts on the kind and under the parent it was given, and creates the item there", async () => {
    const shell = seed();
    await openPreset("subtask", "t1");
    await expect.element(chip("Kind")).toHaveTextContent("Subtask");
    await expect.element(chip("Parent")).toHaveTextContent("KEEL-2 Task one");
    await page.getByRole("textbox", { name: "Title", exact: true }).fill("Proofread");
    await page.getByRole("button", { name: "Create item" }).click();
    await expect.poll(() => shell.callsOf("core_execute:create_item").length).toBe(1);
    expect(
      (shell.callsOf("core_execute:create_item")[0]?.payload as { command: { kind: string; parent: string } })
        .command,
    ).toMatchObject({ kind: "subtask", parent: "t1" });
  });

  it("asks for a parent instead of creating the item elsewhere when the preset one is not offered", async () => {
    const shell = seed();
    await openPreset("task", "gone");
    await page.getByRole("textbox", { name: "Title", exact: true }).fill("Orphan");
    await page.getByRole("button", { name: "Create item" }).click();
    await expect.element(page.getByRole("alert")).toHaveTextContent("Choose a parent.");
    expect(shell.callsOf("core_execute")).toEqual([]);
  });
});

describe("a preset priority and assignees", () => {
  async function openPreset(preset: { priority?: "high"; assignees?: string[] }) {
    await renderWithCore(
      <CreateItemDialog
        initialAssignees={preset.assignees}
        initialPriority={preset.priority}
        onOpenChange={vi.fn()}
        open
        projectId="p1"
      />,
    );
    await expect.element(page.getByRole("textbox", { name: "Title", exact: true })).toBeInTheDocument();
  }

  async function created(shell: Shell) {
    await page.getByRole("textbox", { name: "Title", exact: true }).fill("In the group");
    await page.getByRole("button", { name: "Create item" }).click();
    await expect.poll(() => shell.callsOf("core_execute:create_item").length).toBe(1);
    return (shell.callsOf("core_execute:create_item")[0]?.payload as { command: Record<string, unknown> })
      .command;
  }

  it("starts on the priority and the people it was given, and creates the item with them", async () => {
    const shell = seed();
    await openPreset({ priority: "high", assignees: ["u1"] });
    await expect.element(chip("Priority")).toHaveAccessibleName("Priority: High");
    await expect.element(page.getByRole("combobox", { name: "Assignees: Ada Lovelace" })).toBeInTheDocument();
    expect(await created(shell)).toMatchObject({ priority: "high", assignees: ["u1"] });
  });

  it("leaves the priority and the assignees to the user to change", async () => {
    const shell = seed();
    await openPreset({ priority: "high", assignees: ["u1"] });
    await choose("Priority", "Low");
    await expect.element(chip("Priority")).toHaveAccessibleName("Priority: Low");
    await page.getByRole("combobox", { name: "Assignees: Ada Lovelace" }).click();
    await page.getByRole("option", { name: "Ada Lovelace", exact: true }).click();
    await userEvent.keyboard("{Escape}");
    await expect.element(page.getByRole("combobox", { name: "Assignees: none" })).toBeInTheDocument();
    const command = await created(shell);
    expect(command).toMatchObject({ priority: "low" });
    expect(command).not.toHaveProperty("assignees");
  });

  it("leaves out a start assignee who is deleted or not a person of the workspace", async () => {
    const shell = seed();
    await openPreset({ assignees: ["u2", "u-unknown", "u1"] });
    await expect.element(page.getByRole("combobox", { name: "Assignees: Ada Lovelace" })).toBeInTheDocument();
    const command = await created(shell);
    expect(command).toMatchObject({ assignees: ["u1"] });
    expect(command).not.toHaveProperty("priority");
  });
});

describe("a parent that is no longer offered", () => {
  it("is not replaced by the default parent: the form asks for one and creates nothing", async () => {
    const shell = seed();
    await open();
    await choose("Parent", "KEEL-1 Epic one");
    await expect.element(chip("Parent")).toHaveAccessibleName("Parent: KEEL-1 Epic one");

    shell.state.items = shell.state.items.filter((item) => item.id !== "e1");
    await shell.emitChange();
    await vi.waitFor(() => expect(shell.callsOf("core_query:items")).toHaveLength(2));

    await expect.element(chip("Parent")).toHaveAccessibleName("Parent: none");
    await page.getByRole("textbox", { name: "Title", exact: true }).fill("Orphan");
    await page.getByRole("button", { name: "Create item" }).click();
    await expect.element(page.getByRole("alert")).toHaveTextContent("Choose a parent.");
    expect(shell.callsOf("core_execute")).toEqual([]);
  });

  it("is chosen again from the offered parents", async () => {
    const shell = seed();
    await open();
    await choose("Parent", "KEEL-1 Epic one");
    shell.state.items = shell.state.items.filter((item) => item.id !== "e1");
    await shell.emitChange();
    await vi.waitFor(() => expect(shell.callsOf("core_query:items")).toHaveLength(2));

    await choose("Parent", "KEEL Keel");
    await page.getByRole("textbox", { name: "Title", exact: true }).fill("Under the project");
    await page.getByRole("button", { name: "Create item" }).click();
    await expect.poll(() => shell.callsOf("core_execute:create_item").length).toBe(1);
    expect(
      (shell.callsOf("core_execute:create_item")[0]?.payload as { command: unknown }).command,
    ).toMatchObject({ parent: "p1" });
  });

  it("defaults to the project again after a change of kind drops the chosen parent", async () => {
    const shell = seed();
    await open();
    await choose("Parent", "KEEL-1 Epic one");
    await choose("Kind", "Subtask");
    await choose("Kind", "Task");
    await page.getByRole("textbox", { name: "Title", exact: true }).fill("Default");
    await page.getByRole("button", { name: "Create item" }).click();
    await expect.poll(() => shell.callsOf("core_execute:create_item").length).toBe(1);
    expect(
      (shell.callsOf("core_execute:create_item")[0]?.payload as { command: unknown }).command,
    ).toMatchObject({ kind: "task", parent: "p1" });
  });
});

describe("a chosen status or person that is deleted while the dialog is open", () => {
  const DONE = "s-done";
  const gone = { deleted_at: 0, deleted_by: PERSON };

  async function createdCommand(shell: Shell) {
    await page.getByRole("textbox", { name: "Title", exact: true }).fill("Carry on");
    await page.getByRole("button", { name: "Create item" }).click();
    await expect.poll(() => shell.callsOf("core_execute:create_item").length).toBe(1);
    return (shell.callsOf("core_execute:create_item")[0]?.payload as { command: Record<string, unknown> })
      .command;
  }

  it("makes the status chip show the workflow's initial status, and creates the item in it", async () => {
    const shell = seed();
    // The dialog opens in In progress, the value its status chooser would put back by itself.
    shell.state.workflows = [
      workflow("w1", [
        { id: DOING, name: "In progress", category: "in_progress", color: "#3b82f6" },
        { id: TODO, name: "To do", category: "todo", color: "#6b7280" },
        { id: DONE, name: "Done", category: "done", color: "#22c55e" },
      ]),
    ];
    await open("", DOING);
    await choose("Status", "Done");
    await expect.element(chip("Status")).toHaveAccessibleName("Status: Done");

    shell.state.workflows = shell.state.workflows.map((flow) => ({
      ...flow,
      statuses: flow.statuses.map((status) =>
        status.id === DONE ? { ...status, tombstone: gone } : status,
      ),
    }));
    await shell.emitChange();
    await vi.waitFor(() => expect(shell.callsOf("core_query:list_workflows")).toHaveLength(2));

    await expect.element(chip("Status")).toHaveAccessibleName("Status: To do");
    expect(await createdCommand(shell)).toMatchObject({ status: TODO });
  });

  it("drops a chosen person who is deleted from the assignees chip and from the create", async () => {
    const shell = seed();
    await open();
    await chip("Assignees").click();
    await page.getByRole("option", { name: "Ada Lovelace", exact: true }).click();
    await userEvent.keyboard("{Escape}");
    await expect.element(chip("Assignees")).toHaveAccessibleName("Assignees: Ada Lovelace");

    shell.state.people = shell.state.people.map((candidate) =>
      candidate.id === "u1" ? { ...candidate, tombstone: gone } : candidate,
    );
    await shell.emitChange();
    await vi.waitFor(() => expect(shell.callsOf("core_query:list_people")).toHaveLength(2));

    await expect.element(chip("Assignees")).toHaveAccessibleName("Assignees: none");
    expect(await createdCommand(shell)).not.toHaveProperty("assignees");
  });
});

describe("the chips", () => {
  it("lead with a focused title in the item title size and a row of chips named by property and value", async () => {
    seed();
    await open();
    const title = page.getByRole("textbox", { name: "Title", exact: true });
    await expect.element(title).toHaveFocus();
    await expect.element(title).toHaveAttribute("placeholder", "Item title");
    const control = title.element().closest<HTMLElement>("[data-slot=input-control]");
    expect(control && getComputedStyle(control).fontSize).toBe("20px");
    expect(
      [...document.querySelectorAll("[role=group][aria-label=Properties] button")].map((chip) =>
        chip.getAttribute("aria-label"),
      ),
    ).toEqual([
      "Kind: Task",
      "Parent: KEEL Keel",
      "Status: To do",
      "Priority: none",
      "Assignees: none",
      "Start date: none",
      "Due date: none",
    ]);
  });

  it("show the chosen value, with the property's name for a chip that has none", async () => {
    seed();
    await open();
    await expect.element(chip("Priority")).toHaveTextContent("Priority");
    await choose("Priority", "Urgent");
    await expect.element(chip("Priority")).toHaveAccessibleName("Priority: Urgent");
    await expect.element(chip("Priority")).toHaveTextContent("Urgent");
    await choose("Priority", "No priority");
    await expect.element(chip("Priority")).toHaveAccessibleName("Priority: none");
    await chip("Assignees").click();
    await page.getByRole("option", { name: "Ada Lovelace", exact: true }).click();
    await userEvent.keyboard("{Escape}");
    await expect.element(chip("Assignees")).toHaveAccessibleName("Assignees: Ada Lovelace");
    expect(chip("Assignees").element().textContent).toContain("Ada Lovelace");
  });

  it("offer the workflow's statuses and the live people of the workspace", async () => {
    seed();
    await open();
    await chip("Status").click();
    expect(await openedOptions("Status")).toEqual(["To do", "In progress"]);
    await userEvent.keyboard("{Escape}");
    await chip("Assignees").click();
    expect(await openedOptions("Assignees")).toEqual(["Ada Lovelace"]);
  });

  it("open their chooser from the keyboard", async () => {
    seed();
    await open();
    chip("Status").element().focus();
    await userEvent.keyboard("{Enter}");
    // The list takes the focus a moment after it appears, and a key sent before that goes to the chip.
    await expect.poll(() => document.activeElement?.closest("[role=listbox]")).not.toBeNull();
    await userEvent.keyboard("{ArrowDown}{Enter}");
    await expect.element(chip("Status")).toHaveAccessibleName("Status: In progress");
    dateChip("Due date").element().focus();
    await userEvent.keyboard("{Enter}");
    await expect.element(page.getByRole("grid")).toBeInTheDocument();
  });

  it("search the people of the assignees chooser by name, from a field focused when it opens", async () => {
    const shell = seed();
    shell.state.people.push(person("u3", "Grace Hopper"), person("u4", "Alan Turing"));
    await open();
    await chip("Assignees").click();
    const search = page.getByRole("combobox", { name: "Search people" });
    await expect.element(search).toHaveFocus();
    expect(await openedOptions("Assignees")).toEqual(["Ada Lovelace", "Grace Hopper", "Alan Turing"]);

    await search.fill("hop");
    await expect.poll(() => listedOptions("Assignees")).toEqual(["Grace Hopper"]);
    await search.fill("LOVE");
    await expect.poll(() => listedOptions("Assignees")).toEqual(["Ada Lovelace"]);

    await search.fill("nobody");
    await expect.element(page.getByText("No people found.")).toBeInTheDocument();
    expect(listedOptions("Assignees")).toEqual([]);
  });

  it("add the person chosen from the filtered assignees list", async () => {
    const shell = seed();
    shell.state.people.push(person("u3", "Grace Hopper"));
    await open();
    await page.getByRole("textbox", { name: "Title", exact: true }).fill("Pair on it");
    await chip("Assignees").click();
    await page.getByRole("combobox", { name: "Search people" }).fill("hop");
    await page.getByRole("option", { name: "Grace Hopper", exact: true }).click();
    await userEvent.keyboard("{Escape}");
    await expect.element(chip("Assignees")).toHaveAccessibleName("Assignees: Grace Hopper");
    await page.getByRole("button", { name: "Create item" }).click();
    await expect.poll(() => shell.callsOf("core_execute:create_item").length).toBe(1);
    expect(
      (shell.callsOf("core_execute:create_item")[0]?.payload as { command: { assignees: string[] } })
        .command.assignees,
    ).toEqual(["u3"]);
  });

  it("choose and remove an assignee from the keyboard alone", async () => {
    const shell = seed();
    shell.state.people.push(person("u3", "Grace Hopper"));
    await open();
    chip("Assignees").element().focus();
    await userEvent.keyboard("{Enter}");
    await expect.element(page.getByRole("combobox", { name: "Search people" })).toHaveFocus();
    await userEvent.keyboard("hop{ArrowDown}{Enter}");
    await expect.element(chip("Assignees")).toHaveAccessibleName("Assignees: Grace Hopper");
    // The filter is still "hop": the highlighted person is the one chosen, and Enter again removes them.
    await userEvent.keyboard("{Enter}");
    await expect.element(chip("Assignees")).toHaveAccessibleName("Assignees: none");
  });

  it("are reached by Tab after the title, in order, ahead of the required fields and the buttons", async () => {
    const shell = seed();
    shell.state.fields.push(field("f1", "Notes", "text"));
    await open();
    const order: string[] = [];
    for (let step = 0; step < 11; step += 1) {
      await userEvent.tab();
      const active = document.activeElement;
      order.push(active?.getAttribute("aria-label") ?? active?.textContent?.trim() ?? "");
    }
    expect(order).toEqual([
      "Kind: Task",
      "Parent: KEEL Keel",
      "Status: To do",
      "Priority: none",
      "Assignees: none",
      "Start date: none",
      "Due date: none",
      "Notes",
      "Cancel",
      "Create item",
      "Close",
    ]);
  });
});

describe("creating", () => {
  it("disables the primary button and marks it busy while the item is created", async () => {
    const shell = seed();
    let release: () => void = () => {};
    shell.state.gates.set(
      "core_execute:create_item",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    const onOpenChange = await open("Slow one");
    await page.getByRole("button", { name: "Create item" }).click();
    const create = page.getByRole("button", { name: /Create item/ });
    await expect.element(create).toBeDisabled();
    await expect.element(create).toHaveAttribute("aria-busy", "true");
    release();
    await vi.waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false));
  });

  it("creates with Enter in the title once the form is valid", async () => {
    const shell = seed();
    await open();
    await page.getByRole("textbox", { name: "Title", exact: true }).fill("By keyboard");
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => shell.callsOf("core_execute:create_item").length).toBe(1);
  });
});

describe("dismissing the dialog while the item is created", () => {
  /** A dialog that is controlled as its caller does, so that a close request closes it. */
  async function openControlled(shell: Shell) {
    let release: () => void = () => {};
    shell.state.gates.set(
      "core_execute:create_item",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    const onOpenChange = vi.fn();
    function Host() {
      const [shown, setShown] = useState(true);
      return (
        <CreateItemDialog
          onOpenChange={(next) => {
            onOpenChange(next);
            setShown(next);
          }}
          open={shown}
          projectId="p1"
        />
      );
    }
    await renderWithCore(<Host />);
    await expect.element(page.getByRole("textbox", { name: "Title", exact: true })).toBeInTheDocument();
    return { onOpenChange, release: () => release() };
  }

  it("ignores Cancel, the close button and Escape until the answer, then closes", async () => {
    const shell = seed();
    const { onOpenChange, release } = await openControlled(shell);
    await page.getByRole("textbox", { name: "Title", exact: true }).fill("Slow one");
    await page.getByRole("button", { name: "Create item" }).click();

    const dialog = page.getByRole("dialog", { name: "New item" });
    await expect.element(page.getByRole("button", { name: "Cancel", exact: true })).toBeDisabled();
    await expect.element(page.getByRole("button", { name: "Close", exact: true })).toBeDisabled();
    await userEvent.keyboard("{Escape}");
    await settled();
    await expect.element(dialog).toBeInTheDocument();
    expect(onOpenChange).not.toHaveBeenCalled();

    release();
    await expect.element(dialog).not.toBeInTheDocument();
    expect(onOpenChange).toHaveBeenCalledWith(false);
    expect(shell.callsOf("core_execute:create_item")).toHaveLength(1);
  });

  it("can be dismissed again once the create is refused, and keeps what was typed until then", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:create_item",
      refuse({ kind: "storage", message: "The workspace could not be written." }),
    );
    const { release } = await openControlled(shell);
    await page.getByRole("textbox", { name: "Title", exact: true }).fill("Refused");
    await page.getByRole("button", { name: "Create item" }).click();
    await userEvent.keyboard("{Escape}");
    const dialog = page.getByRole("dialog", { name: "New item" });
    await settled();
    await expect.element(dialog).toBeInTheDocument();

    release();
    await expect.element(page.getByRole("alert")).toHaveTextContent("The workspace could not be written.");
    await expect.element(page.getByRole("textbox", { name: "Title", exact: true })).toHaveValue("Refused");
    await expect.element(page.getByRole("button", { name: "Cancel", exact: true })).toBeEnabled();
    await userEvent.keyboard("{Escape}");
    await expect.element(dialog).not.toBeInTheDocument();
  });
});

describe("the dialog in a read-only workspace", () => {
  it("disables Create item, and creates nothing for Enter in the title", async () => {
    const shell = seed();
    const { client } = await renderWithCore(
      <CreateItemDialog onOpenChange={vi.fn()} open projectId="p1" />,
    );
    const title = page.getByRole("textbox", { name: "Title", exact: true });
    await expect.element(title).toBeInTheDocument();
    await title.fill("Typed");
    client.setQueryData(WORKSPACE_INFO_KEY, workspaceInfo(true));
    await expect.element(page.getByRole("button", { name: "Create item" })).toBeDisabled();
    await userEvent.keyboard("{Enter}");
    await new Promise((resolve) => setTimeout(resolve, 150));
    expect(shell.callsOf("core_execute")).toEqual([]);
  });

  it("keeps Create item enabled in a writable workspace", async () => {
    seed();
    await open();
    await expect.element(page.getByRole("button", { name: "Create item" })).toBeEnabled();
  });
});
