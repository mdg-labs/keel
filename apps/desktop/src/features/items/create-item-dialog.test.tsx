import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import type { FieldDef_Serialize, FieldType } from "@/lib/bindings.gen";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node, PERSON, person, refuse, workflow } from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
import "@/styles/globals.css";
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

async function choose(trigger: string, option: string) {
  await page.getByRole("combobox", { name: trigger, exact: true }).click();
  await page.getByRole("option", { name: option, exact: true }).click();
}

async function parentOptions(): Promise<string[]> {
  await page.getByRole("combobox", { name: "Parent", exact: true }).click();
  // A popup that was just closed can still be leaving the page: the one opened last is the parent's.
  const popup = [...document.querySelectorAll("[role=listbox]")].at(-1);
  return [...(popup?.querySelectorAll("[role=option]") ?? [])].map((option) =>
    (option.textContent ?? "").trim(),
  );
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
    await expect
      .element(page.getByRole("combobox", { name: "Parent", exact: true }))
      .not.toBeInTheDocument();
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
    await page.getByRole("combobox", { name: "Assignees", exact: true }).click();
    await page.getByRole("option", { name: "Ada Lovelace", exact: true }).click();
    // The list of a multiple choice stays open, and keeps the rest of the page out of reach.
    await userEvent.keyboard("{Escape}");
    await page.getByRole("button", { name: "Start date", exact: true }).click();
    await page.getByRole("button", { name: /June 15th, 2026/ }).click();
    // The start-date calendar can still be leaving the page when the due-date one opens.
    await expect.element(page.getByRole("grid")).not.toBeInTheDocument();
    await page.getByRole("button", { name: "Due date", exact: true }).click();
    await page.getByRole("button", { name: /June 20th, 2026/ }).click();
    await page.getByRole("textbox", { name: "Notes", exact: true }).fill("Remember the index");
    await page.getByRole("textbox", { name: "Estimate", exact: true }).fill("3");
    await choose("Component", "UI");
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
    await expect.poll(() => errorAt("Parent")).toBe("Choose a parent.");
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
    await expect
      .element(page.getByRole("textbox", { name: "Title", exact: true }))
      .not.toBeInTheDocument();
    release();
    await expect.element(page.getByRole("textbox", { name: "Title", exact: true })).toBeInTheDocument();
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
    await expect
      .element(page.getByRole("combobox", { name: "Parent", exact: true }))
      .toBeInTheDocument();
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
    await expect.element(page.getByRole("combobox", { name: "Kind", exact: true })).toHaveTextContent("Subtask");
    await expect
      .element(page.getByRole("combobox", { name: "Parent", exact: true }))
      .toHaveTextContent("KEEL-2 Task one");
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
    await expect.poll(() => errorAt("Parent")).toBe("Choose a parent.");
    expect(shell.callsOf("core_execute")).toEqual([]);
  });
});
