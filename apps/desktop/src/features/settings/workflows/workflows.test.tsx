import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import { answersDrawn } from "@/test/answers-drawn";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node, refuse, workflow } from "@/test/mock-core";

type Shell = ReturnType<typeof installMockCore>;

const TODO = "s-todo";
const DOING = "s-doing";
const DONE = "s-done";

/** A shell with the workflow `w1` (three statuses) that the project `p1` follows, and `w2`, followed by none. */
function seed(options: { readOnly?: boolean } = {}): Shell {
  const shell = installMockCore(options);
  const project = node("p1", "project", "KEEL", "Keel");
  project.workflow = "w1";
  shell.state.projects.push(project);
  shell.state.workflows.push(
    workflow("w1", [
      { id: TODO, name: "To do", category: "todo", color: "#6b7280" },
      { id: DOING, name: "In progress", category: "in_progress", color: "#3b82f6" },
      { id: DONE, name: "Done", category: "done", color: "#22c55e" },
    ]),
    workflow("w2", [
      { id: "b-open", name: "Open", category: "todo", color: "#6b7280" },
      { id: "b-closed", name: "Closed", category: "done", color: "#22c55e" },
    ]),
  );
  const [, bugs] = shell.state.workflows;
  if (bugs) bugs.name = "Bugs";
  return shell;
}

/** The command of the last `core_execute` of `type`. */
function lastCommand(shell: Shell, type: string): unknown {
  const call = shell.callsOf(`core_execute:${type}`).at(-1);
  return (call?.payload as { command: unknown } | undefined)?.command;
}

/** The names of the statuses on the workflow page, in the order shown. */
function statusNames(): string[] {
  return [
    ...document.querySelectorAll("li[data-slot=settings-row] [data-slot=status-mark]"),
  ].map((mark) => mark.getAttribute("aria-label") ?? "");
}

const DUPLICATE_DONE =
  'invalid: more than one live status is named "Done" (names compare case-insensitively)';
const DELETED_WORKFLOW = "invalid: workflow w2 is deleted";
const LAST_DONE = `invalid: status ${DONE} is the last live Done status`;

/** Opens the "…" menu of a row and picks one of its items. */
async function pickFromMenu(row: string, item: string) {
  await page.getByRole("button", { name: `${row} actions`, exact: true }).click();
  await page.getByRole("menuitem", { name: item, exact: true }).click();
  // The menu can outlast the click that opens a dialog. One that goes while nothing has the focus,
  // as after a dialog's submit button is disabled, focuses its trigger, whose tooltip then takes the
  // next Escape. The DOM is asked, since a modal dialog hides the menu from queries by role.
  await expect.poll(() => document.querySelector("[data-slot=menu-popup]")).toBeNull();
}

/** Holds the command `type` until the returned function is called. */
function hold(shell: Shell, type: string): () => void {
  let release: () => void = () => {};
  shell.state.gates.set(
    `core_execute:${type}`,
    new Promise<void>((resolve) => {
      release = resolve;
    }),
  );
  return () => release();
}

async function choose(trigger: string, option: string) {
  await page.getByRole("combobox", { name: trigger, exact: true }).click();
  await page.getByRole("option", { name: option, exact: true }).click();
}

/** Waits out the exit transition of a dialog, so that a dialog that was dismissed is gone. */
function settled(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 400));
}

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

describe("the workflow list", () => {
  it("shows the projects that follow each workflow as one line, and says when none does", async () => {
    seed();
    await renderApp("/settings/workflows");
    await expect
      .element(page.getByRole("link", { name: "Default", exact: true }))
      .toHaveAccessibleDescription("Used by KEEL Keel");
    await expect
      .element(page.getByRole("link", { name: "Bugs", exact: true }))
      .toHaveAccessibleDescription("No project follows this workflow");
  });

  it("is a settings page whose one heading is in the header bar, with a row per workflow", async () => {
    seed();
    const { router } = await renderApp("/settings/workflows");
    await expect
      .element(page.getByRole("heading", { level: 1, name: "Workflows", exact: true }))
      .toBeInTheDocument();
    expect(page.getByRole("heading", { level: 1 }).elements()).toHaveLength(1);
    expect(document.querySelectorAll("[data-slot=settings-page]")).toHaveLength(1);
    expect(document.querySelectorAll("[data-slot=settings-row]")).toHaveLength(2);
    expect(document.querySelector("table")).toBeNull();

    await page.getByRole("link", { name: "Bugs", exact: true }).click();
    expect(router.state.location.pathname).toBe("/settings/workflows/w2");
    await expect
      .element(page.getByRole("heading", { level: 1, name: "Bugs", exact: true }))
      .toBeInTheDocument();
  });

  it("offers Rename in the menu of a row and has no other button per row", async () => {
    seed();
    await renderApp("/settings/workflows");
    await page.getByRole("button", { name: "Bugs actions", exact: true }).click();
    await expect.element(page.getByRole("menuitem", { name: "Rename", exact: true })).toBeInTheDocument();
    expect(page.getByRole("menuitem").elements()).toHaveLength(1);
  });

  it("shows a skeleton while the workflows load", async () => {
    const shell = seed();
    let release = () => {};
    shell.state.gates.set(
      "core_query:list_workflows",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderApp("/settings/workflows");
    await expect.element(page.getByRole("status", { name: "Loading workflows" })).toBeInTheDocument();
    release();
    await expect.element(page.getByRole("link", { name: "Default", exact: true })).toBeInTheDocument();
    expect(page.getByRole("status", { name: "Loading workflows" }).elements()).toHaveLength(0);
  });

  it("says when the workspace has no workflow", async () => {
    installMockCore();
    await renderApp("/settings/workflows");
    await expect.element(page.getByText("No workflows", { exact: true })).toBeInTheDocument();
  });

  it("shows the error with a retry, never an empty list", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_query:list_workflows",
      refuse({ kind: "storage", message: "the index is unreadable" }),
    );
    await renderApp("/settings/workflows");
    await expect
      .element(page.getByText("The workflows could not be loaded", { exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByText("the index is unreadable", { exact: true })).toBeInTheDocument();
    expect(page.getByText("No workflows", { exact: true }).elements()).toHaveLength(0);

    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(page.getByRole("link", { name: "Default", exact: true })).toBeInTheDocument();
  });

  it("creates a workflow with its statuses and shows it after the refetch", async () => {
    const shell = seed();
    await renderApp("/settings/workflows");
    await page.getByRole("button", { name: "New workflow", exact: true }).click();
    await page.getByRole("textbox", { name: "Workflow name", exact: true }).fill("Support");
    await page.getByRole("textbox", { name: "Status 1 name", exact: true }).fill("Backlog");
    await page.getByRole("button", { name: "Add status", exact: true }).click();
    await page.getByRole("textbox", { name: "Status 3 name", exact: true }).fill("Review");
    await page.getByRole("button", { name: "Create workflow", exact: true }).click();

    await expect.element(page.getByRole("link", { name: "Support", exact: true })).toBeInTheDocument();
    expect(lastCommand(shell, "create_workflow")).toEqual({
      type: "create_workflow",
      name: "Support",
      statuses: [
        { name: "Backlog", category: "todo", color: "#6b7280" },
        { name: "Done", category: "done", color: "#22c55e" },
        { name: "Review", category: "in_progress", color: "#3b82f6" },
      ],
    });
  });

  it("cannot confirm the create dialog without a to do and a done status", async () => {
    const shell = seed();
    await renderApp("/settings/workflows");
    await page.getByRole("button", { name: "New workflow", exact: true }).click();
    await page.getByRole("textbox", { name: "Workflow name", exact: true }).fill("Support");
    const create = page.getByRole("button", { name: "Create workflow", exact: true });
    await expect.element(create).toBeEnabled();

    await choose("Status 2 category", "In progress");
    await expect.element(create).toBeDisabled();
    await expect
      .element(page.getByText("A workflow needs at least one To do and one Done status.", { exact: true }))
      .toBeInTheDocument();
    await choose("Status 2 category", "Done");
    await expect.element(create).toBeEnabled();

    await choose("Status 1 category", "Done");
    await expect.element(create).toBeDisabled();
    expect(shell.callsOf("core_execute:create_workflow")).toHaveLength(0);
  });

  it("cannot confirm the create dialog without a name", async () => {
    seed();
    await renderApp("/settings/workflows");
    await page.getByRole("button", { name: "New workflow", exact: true }).click();
    await expect
      .element(page.getByRole("button", { name: "Create workflow", exact: true }))
      .toBeDisabled();
  });

  it("shows the core's refusal of a workflow in the create dialog", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:create_workflow",
      refuse({
        kind: "validation",
        message: 'more than one live status is named "done" (names compare case-insensitively)',
      }),
    );
    await renderApp("/settings/workflows");
    await page.getByRole("button", { name: "New workflow", exact: true }).click();
    await page.getByRole("textbox", { name: "Workflow name", exact: true }).fill("Support");
    await page.getByRole("button", { name: "Create workflow", exact: true }).click();
    await expect
      .element(
        page
          .getByRole("dialog")
          .getByText('more than one live status is named "done" (names compare case-insensitively)'),
      )
      .toBeInTheDocument();
  });

  it("sends the create again after a refusal once the name is changed", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:create_workflow",
      refuse({ kind: "validation", message: DUPLICATE_DONE }),
    );
    await renderApp("/settings/workflows");
    await page.getByRole("button", { name: "New workflow", exact: true }).click();
    const name = page.getByRole("textbox", { name: "Workflow name", exact: true });
    await name.fill("Support");
    await page.getByRole("button", { name: "Create workflow", exact: true }).click();
    await expect.element(page.getByRole("dialog").getByText(DUPLICATE_DONE)).toBeInTheDocument();

    await name.fill("Support 2");
    await page.getByRole("button", { name: "Create workflow", exact: true }).click();
    await expect.poll(() => shell.callsOf("core_execute:create_workflow")).toHaveLength(2);
    expect(lastCommand(shell, "create_workflow")).toMatchObject({ name: "Support 2" });
    await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
  });

  it("clears the refusal of the create dialog when a status is edited", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:create_workflow",
      refuse({ kind: "validation", message: DUPLICATE_DONE }),
    );
    await renderApp("/settings/workflows");
    await page.getByRole("button", { name: "New workflow", exact: true }).click();
    await page.getByRole("textbox", { name: "Workflow name", exact: true }).fill("Support");
    await page.getByRole("button", { name: "Create workflow", exact: true }).click();
    await expect.element(page.getByRole("dialog").getByText(DUPLICATE_DONE)).toBeInTheDocument();

    await page.getByRole("textbox", { name: "Status 2 name", exact: true }).fill("Finished");
    expect(page.getByText(DUPLICATE_DONE).elements()).toHaveLength(0);
  });

  it("keeps the create dialog open through Cancel, the close button and Escape until the answer, then closes", async () => {
    const shell = seed();
    const release = hold(shell, "create_workflow");
    await renderApp("/settings/workflows");
    await page.getByRole("button", { name: "New workflow", exact: true }).click();
    await page.getByRole("textbox", { name: "Workflow name", exact: true }).fill("Support");
    await page.getByRole("button", { name: "Create workflow", exact: true }).click();

    const dialog = page.getByRole("dialog", { name: "New workflow" });
    await expect.element(page.getByRole("button", { name: "Cancel", exact: true })).toBeDisabled();
    await expect.element(page.getByRole("button", { name: "Close", exact: true })).toBeDisabled();
    await userEvent.keyboard("{Escape}");
    await settled();
    await expect.element(dialog).toBeInTheDocument();

    release();
    await expect.element(dialog).not.toBeInTheDocument();
    await expect.element(page.getByRole("link", { name: "Support", exact: true })).toBeInTheDocument();
    expect(shell.callsOf("core_execute:create_workflow")).toHaveLength(1);
  });

  it("lets the create dialog be dismissed again once the command is refused", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:create_workflow",
      refuse({ kind: "validation", message: DUPLICATE_DONE }),
    );
    const release = hold(shell, "create_workflow");
    await renderApp("/settings/workflows");
    await page.getByRole("button", { name: "New workflow", exact: true }).click();
    await page.getByRole("textbox", { name: "Workflow name", exact: true }).fill("Support");
    await page.getByRole("button", { name: "Create workflow", exact: true }).click();
    await userEvent.keyboard("{Escape}");
    const dialog = page.getByRole("dialog", { name: "New workflow" });
    await settled();
    await expect.element(dialog).toBeInTheDocument();

    release();
    await expect.element(dialog.getByText(DUPLICATE_DONE)).toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Cancel", exact: true })).toBeEnabled();
    await userEvent.keyboard("{Escape}");
    await expect.element(dialog).not.toBeInTheDocument();
  });

  it("clears the refusal at the name of the rename dialog when the name is edited", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:rename_workflow",
      refuse({ kind: "validation", message: DELETED_WORKFLOW }),
    );
    await renderApp("/settings/workflows");
    await pickFromMenu("Bugs", "Rename");
    const name = page.getByRole("textbox", { name: "Workflow name", exact: true });
    await name.fill("Defects");
    await page.getByRole("button", { name: "Rename", exact: true }).click();
    await expect.element(page.getByRole("dialog").getByText(DELETED_WORKFLOW)).toBeInTheDocument();
    await expect.element(name).toHaveAttribute("aria-invalid", "true");

    await name.fill("Faults");
    expect(page.getByText(DELETED_WORKFLOW).elements()).toHaveLength(0);
    await expect.element(name).not.toHaveAttribute("aria-invalid", "true");

    await name.fill("");
    await page.getByRole("button", { name: "Rename", exact: true }).click();
    await expect.element(page.getByText("Enter a name.", { exact: true })).toBeInTheDocument();
    await name.fill("F");
    expect(page.getByText("Enter a name.", { exact: true }).elements()).toHaveLength(0);
  });

  it("renames a workflow and shows the new name after the refetch", async () => {
    const shell = seed();
    await renderApp("/settings/workflows");
    await pickFromMenu("Bugs", "Rename");
    const name = page.getByRole("textbox", { name: "Workflow name", exact: true });
    await expect.element(name).toHaveValue("Bugs");
    await name.fill("Defects");
    await page.getByRole("button", { name: "Rename", exact: true }).click();

    await expect.element(page.getByRole("link", { name: "Defects", exact: true })).toBeInTheDocument();
    expect(page.getByRole("link", { name: "Bugs", exact: true }).elements()).toHaveLength(0);
    expect(lastCommand(shell, "rename_workflow")).toEqual({
      type: "rename_workflow",
      id: "w2",
      name: "Defects",
    });
  });

  it("sends the rename again after a refusal once the name is changed", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:rename_workflow",
      refuse({ kind: "validation", message: DELETED_WORKFLOW }),
    );
    await renderApp("/settings/workflows");
    await pickFromMenu("Bugs", "Rename");
    const name = page.getByRole("textbox", { name: "Workflow name", exact: true });
    await name.fill("Defects");
    await page.getByRole("button", { name: "Rename", exact: true }).click();
    await expect.element(page.getByRole("dialog").getByText(DELETED_WORKFLOW)).toBeInTheDocument();
    await expect.element(name).toHaveAttribute("aria-invalid", "true");
    await expect.element(name).toHaveAccessibleDescription(DELETED_WORKFLOW);

    await name.fill("Faults");
    await page.getByRole("button", { name: "Rename", exact: true }).click();
    await expect.poll(() => shell.callsOf("core_execute:rename_workflow")).toHaveLength(2);
    expect(lastCommand(shell, "rename_workflow")).toEqual({
      type: "rename_workflow",
      id: "w2",
      name: "Faults",
    });
    await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
  });

  it("sends the rename again for the same name and shows the refusal again", async () => {
    const shell = seed();
    const refusal = refuse({ kind: "validation", message: DELETED_WORKFLOW });
    shell.state.failNext.set("core_execute:rename_workflow", refusal);
    await renderApp("/settings/workflows");
    await pickFromMenu("Bugs", "Rename");
    const name = page.getByRole("textbox", { name: "Workflow name", exact: true });
    await name.fill("Defects");
    await page.getByRole("button", { name: "Rename", exact: true }).click();
    await expect.element(page.getByRole("dialog").getByText(DELETED_WORKFLOW)).toBeInTheDocument();

    shell.state.failNext.set("core_execute:rename_workflow", refusal);
    await page.getByRole("button", { name: "Rename", exact: true }).click();
    await expect.poll(() => shell.callsOf("core_execute:rename_workflow")).toHaveLength(2);
    await expect.element(page.getByRole("dialog").getByText(DELETED_WORKFLOW)).toBeInTheDocument();
    await expect.element(name).toHaveAttribute("aria-invalid", "true");
  });
});

describe("the workflow page", () => {
  it("shows the live statuses in order and the projects that follow the workflow", async () => {
    const shell = seed();
    const gone = shell.state.workflows[0]?.statuses[1];
    if (gone) gone.tombstone = { deleted_at: 0, deleted_by: "u" };
    await renderApp("/settings/workflows/w1");
    await expect
      .element(page.getByRole("heading", { level: 1, name: "Default", exact: true }))
      .toBeInTheDocument();
    await expect.poll(statusNames).toEqual(["To do", "Done"]);
    await expect
      .element(page.getByRole("main").getByText("Used by KEEL Keel", { exact: true }))
      .toBeInTheDocument();
  });

  it("is a settings page with a Statuses and a Transitions section and one heading", async () => {
    seed();
    await renderApp("/settings/workflows/w1");
    await expect
      .element(page.getByRole("heading", { level: 2, name: "Statuses", exact: true }))
      .toBeInTheDocument();
    await expect
      .element(page.getByRole("heading", { level: 2, name: "Transitions", exact: true }))
      .toBeInTheDocument();
    expect(page.getByRole("heading", { level: 1 }).elements()).toHaveLength(1);
    expect(page.getByRole("link", { name: "Workflows", exact: true }).elements().length).toBe(1);
    expect(document.querySelector("main table")).toBeNull();
  });

  it("shows each status with its mark, its category and the controls of its row", async () => {
    seed();
    await renderApp("/settings/workflows/w1");
    await expect.poll(statusNames).toEqual(["To do", "In progress", "Done"]);
    const marks = [...document.querySelectorAll("li[data-slot=settings-row] [data-slot=status-mark]")];
    expect(marks.map((mark) => mark.getAttribute("data-category"))).toEqual([
      "todo",
      "in_progress",
      "done",
    ]);
    expect(document.querySelector("[data-slot=status-color]")).toBeNull();
    await expect
      .element(page.getByRole("combobox", { name: "Category of In progress", exact: true }))
      .toHaveTextContent("In progress");
    await page.getByRole("button", { name: "In progress actions", exact: true }).click();
    await expect.element(page.getByRole("menuitem", { name: "Rename", exact: true })).toBeInTheDocument();
    await expect.element(page.getByRole("menuitem", { name: "Delete", exact: true })).toBeInTheDocument();
  });

  it("shows a tooltip for the move buttons", async () => {
    seed();
    await renderApp("/settings/workflows/w1");
    await page.getByRole("button", { name: "Move In progress up", exact: true }).hover();
    await expect.element(page.getByText("Move In progress up", { exact: true })).toBeVisible();
  });

  it("says when no project follows the workflow", async () => {
    seed();
    await renderApp("/settings/workflows/w2");
    await expect
      .element(page.getByText("No project follows this workflow", { exact: true }))
      .toBeInTheDocument();
  });

  it("says when the workflow does not exist", async () => {
    seed();
    await renderApp("/settings/workflows/nope");
    await expect.element(page.getByText("Workflow not found", { exact: true })).toBeInTheDocument();
  });

  it("shows a skeleton while the workflow loads", async () => {
    const shell = seed();
    let release = () => {};
    shell.state.gates.set(
      "core_query:list_workflows",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderApp("/settings/workflows/w1");
    await expect.element(page.getByRole("status", { name: "Loading the workflow" })).toBeInTheDocument();
    release();
    await expect
      .element(page.getByRole("heading", { level: 1, name: "Default", exact: true }))
      .toBeInTheDocument();
  });

  it("shows the error with a retry, never a missing workflow", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_query:list_workflows",
      refuse({ kind: "storage", message: "the index is unreadable" }),
    );
    await renderApp("/settings/workflows/w1");
    await expect
      .element(page.getByText("The workflow could not be loaded", { exact: true }))
      .toBeInTheDocument();
    expect(page.getByText("Workflow not found", { exact: true }).elements()).toHaveLength(0);

    await page.getByRole("button", { name: "Try again" }).click();
    await expect
      .element(page.getByRole("heading", { level: 1, name: "Default", exact: true }))
      .toBeInTheDocument();
  });

  it("renames the workflow", async () => {
    const shell = seed();
    await renderApp("/settings/workflows/w1");
    await page.getByRole("button", { name: "Rename workflow", exact: true }).click();
    await page.getByRole("textbox", { name: "Workflow name", exact: true }).fill("Delivery");
    await page.getByRole("button", { name: "Rename", exact: true }).click();
    await expect
      .element(page.getByRole("heading", { level: 1, name: "Delivery", exact: true }))
      .toBeInTheDocument();
    expect(lastCommand(shell, "rename_workflow")).toEqual({
      type: "rename_workflow",
      id: "w1",
      name: "Delivery",
    });
  });

  it("adds a status last, with its category and colour", async () => {
    const shell = seed();
    await renderApp("/settings/workflows/w1");
    await page.getByRole("button", { name: "Add status", exact: true }).click();
    await page.getByRole("textbox", { name: "Status name", exact: true }).fill("Review");
    await choose("Colour", "Purple");
    await page.getByRole("dialog").getByRole("button", { name: "Add status", exact: true }).click();

    await expect.poll(statusNames).toEqual(["To do", "In progress", "Done", "Review"]);
    expect(lastCommand(shell, "add_status")).toEqual({
      type: "add_status",
      workflow: "w1",
      name: "Review",
      category: "in_progress",
      color: "#a855f7",
      after: null,
    });
  });

  it("shows a duplicate name at the name of the add dialog", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:add_status",
      refuse({
        kind: "validation",
        message: 'more than one live status is named "Done" (names compare case-insensitively)',
      }),
    );
    await renderApp("/settings/workflows/w1");
    await page.getByRole("button", { name: "Add status", exact: true }).click();
    await page.getByRole("textbox", { name: "Status name", exact: true }).fill("Done");
    await page.getByRole("dialog").getByRole("button", { name: "Add status", exact: true }).click();

    const message = page.getByText(
      'more than one live status is named "Done" (names compare case-insensitively)',
    );
    await expect.element(message).toBeInTheDocument();
    const field = message.element().closest("[data-slot=field]");
    expect(field?.querySelector("input[aria-label='Status name']")).not.toBeNull();
    expect(statusNames()).toEqual(["To do", "In progress", "Done"]);
  });

  it("renames a status", async () => {
    const shell = seed();
    await renderApp("/settings/workflows/w1");
    await pickFromMenu("In progress", "Rename");
    const name = page.getByRole("textbox", { name: "Status name", exact: true });
    await expect.element(name).toHaveValue("In progress");
    await name.fill("Doing");
    await page.getByRole("dialog").getByRole("button", { name: "Rename", exact: true }).click();

    await expect.poll(statusNames).toEqual(["To do", "Doing", "Done"]);
    expect(lastCommand(shell, "rename_status")).toEqual({
      type: "rename_status",
      status: DOING,
      name: "Doing",
    });
  });

  it("closes an open status dialog when the route changes to another workflow", async () => {
    seed();
    const { router } = await renderApp("/settings/workflows/w1");
    await pickFromMenu("In progress", "Rename");
    await expect
      .element(page.getByRole("textbox", { name: "Status name", exact: true }))
      .toHaveValue("In progress");

    await router.navigate({ to: "/settings/workflows/$workflowId", params: { workflowId: "w2" } });

    await expect
      .element(page.getByRole("heading", { level: 1, name: "Bugs", exact: true }))
      .toBeInTheDocument();
    expect(page.getByRole("dialog").elements()).toHaveLength(0);
    expect(page.getByRole("textbox", { name: "Status name", exact: true }).elements()).toHaveLength(0);
  });

  it("shows a duplicate name at the name of the rename dialog", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:rename_status",
      refuse({
        kind: "validation",
        message: 'more than one live status is named "done" (names compare case-insensitively)',
      }),
    );
    await renderApp("/settings/workflows/w1");
    await pickFromMenu("In progress", "Rename");
    await page.getByRole("textbox", { name: "Status name", exact: true }).fill("done");
    await page.getByRole("dialog").getByRole("button", { name: "Rename", exact: true }).click();
    const message = page.getByText(
      'more than one live status is named "done" (names compare case-insensitively)',
    );
    await expect.element(message).toBeInTheDocument();
    expect(
      message.element().closest("[data-slot=field]")?.querySelector("input[aria-label='Status name']"),
    ).not.toBeNull();
  });

  it("sends the add again after a refusal once the name is changed", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:add_status",
      refuse({ kind: "validation", message: DUPLICATE_DONE }),
    );
    await renderApp("/settings/workflows/w1");
    await page.getByRole("button", { name: "Add status", exact: true }).click();
    const name = page.getByRole("textbox", { name: "Status name", exact: true });
    await name.fill("Done");
    await page.getByRole("dialog").getByRole("button", { name: "Add status", exact: true }).click();
    await expect.element(page.getByText(DUPLICATE_DONE)).toBeInTheDocument();
    await expect.element(name).toHaveAttribute("aria-invalid", "true");
    await expect.element(name).toHaveAccessibleDescription(DUPLICATE_DONE);

    await name.fill("Review");
    await page.getByRole("dialog").getByRole("button", { name: "Add status", exact: true }).click();
    await expect.poll(() => shell.callsOf("core_execute:add_status")).toHaveLength(2);
    expect(lastCommand(shell, "add_status")).toMatchObject({ type: "add_status", name: "Review" });
    await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
  });

  it("sends the add again for the same name and shows the refusal again", async () => {
    const shell = seed();
    const refusal = refuse({ kind: "validation", message: DUPLICATE_DONE });
    shell.state.failNext.set("core_execute:add_status", refusal);
    await renderApp("/settings/workflows/w1");
    await page.getByRole("button", { name: "Add status", exact: true }).click();
    const name = page.getByRole("textbox", { name: "Status name", exact: true });
    await name.fill("Done");
    await page.getByRole("dialog").getByRole("button", { name: "Add status", exact: true }).click();
    await expect.element(page.getByText(DUPLICATE_DONE)).toBeInTheDocument();

    shell.state.failNext.set("core_execute:add_status", refusal);
    await page.getByRole("dialog").getByRole("button", { name: "Add status", exact: true }).click();
    await expect.poll(() => shell.callsOf("core_execute:add_status")).toHaveLength(2);
    await expect.element(page.getByText(DUPLICATE_DONE)).toBeInTheDocument();
    await expect.element(name).toHaveAttribute("aria-invalid", "true");
  });

  it("sends the status rename again after a refusal once the name is changed", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:rename_status",
      refuse({ kind: "validation", message: DUPLICATE_DONE }),
    );
    await renderApp("/settings/workflows/w1");
    await pickFromMenu("In progress", "Rename");
    const name = page.getByRole("textbox", { name: "Status name", exact: true });
    await name.fill("Done");
    await page.getByRole("dialog").getByRole("button", { name: "Rename", exact: true }).click();
    await expect.element(page.getByText(DUPLICATE_DONE)).toBeInTheDocument();
    await expect.element(name).toHaveAttribute("aria-invalid", "true");
    await expect.element(name).toHaveAccessibleDescription(DUPLICATE_DONE);

    await name.fill("Doing");
    await page.getByRole("dialog").getByRole("button", { name: "Rename", exact: true }).click();
    await expect.poll(() => shell.callsOf("core_execute:rename_status")).toHaveLength(2);
    expect(lastCommand(shell, "rename_status")).toEqual({
      type: "rename_status",
      status: DOING,
      name: "Doing",
    });
    await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
  });

  it("clears the refusal at the name of the status dialog when the name is edited", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:add_status",
      refuse({ kind: "validation", message: DUPLICATE_DONE }),
    );
    await renderApp("/settings/workflows/w1");
    await page.getByRole("button", { name: "Add status", exact: true }).click();
    const name = page.getByRole("textbox", { name: "Status name", exact: true });
    await name.fill("Done");
    await page.getByRole("dialog").getByRole("button", { name: "Add status", exact: true }).click();
    await expect.element(page.getByText(DUPLICATE_DONE)).toBeInTheDocument();
    await expect.element(name).toHaveAttribute("aria-invalid", "true");

    await name.fill("Review");
    expect(page.getByText(DUPLICATE_DONE).elements()).toHaveLength(0);
    await expect.element(name).not.toHaveAttribute("aria-invalid", "true");
  });

  it("sends the status rename again for the same name and shows the refusal again", async () => {
    const shell = seed();
    const refusal = refuse({ kind: "validation", message: DUPLICATE_DONE });
    shell.state.failNext.set("core_execute:rename_status", refusal);
    await renderApp("/settings/workflows/w1");
    await pickFromMenu("In progress", "Rename");
    const name = page.getByRole("textbox", { name: "Status name", exact: true });
    await name.fill("Done");
    await page.getByRole("dialog").getByRole("button", { name: "Rename", exact: true }).click();
    await expect.element(page.getByText(DUPLICATE_DONE)).toBeInTheDocument();

    shell.state.failNext.set("core_execute:rename_status", refusal);
    await page.getByRole("dialog").getByRole("button", { name: "Rename", exact: true }).click();
    await expect.poll(() => shell.callsOf("core_execute:rename_status")).toHaveLength(2);
    await expect.element(page.getByText(DUPLICATE_DONE)).toBeInTheDocument();
    await expect.element(name).toHaveAttribute("aria-invalid", "true");
  });

  it("changes the category of a status", async () => {
    const shell = seed();
    await renderApp("/settings/workflows/w1");
    await choose("Category of In progress", "Done");

    await expect
      .element(page.getByRole("combobox", { name: "Category of In progress", exact: true }))
      .toHaveTextContent("Done");
    expect(lastCommand(shell, "set_status_category")).toEqual({
      type: "set_status_category",
      status: DOING,
      category: "done",
    });
  });

  it("shows the refusal of the last to do or done status at the category of its row", async () => {
    const shell = seed();
    const message = "the workflow has no live status in the done category";
    shell.state.failNext.set(
      "core_execute:set_status_category",
      refuse({ kind: "validation", message }),
    );
    await renderApp("/settings/workflows/w1");
    await choose("Category of Done", "To do");

    await expect.element(page.getByText(message, { exact: true })).toBeInTheDocument();
    const row = page.getByText(message, { exact: true }).element().closest("li");
    expect(row?.querySelector("[aria-label='Category of Done']")).not.toBeNull();
    await expect
      .element(page.getByRole("combobox", { name: "Category of Done", exact: true }))
      .toHaveTextContent("Done");
  });

  it("moves a status up", async () => {
    const shell = seed();
    await renderApp("/settings/workflows/w1");
    await page.getByRole("button", { name: "Move In progress up", exact: true }).click();

    await expect.poll(statusNames).toEqual(["In progress", "To do", "Done"]);
    expect(lastCommand(shell, "reorder_status")).toEqual({
      type: "reorder_status",
      status: DOING,
      between: [null, TODO],
    });
  });

  it("moves a status down", async () => {
    const shell = seed();
    await renderApp("/settings/workflows/w1");
    await page.getByRole("button", { name: "Move To do down", exact: true }).click();

    await expect.poll(statusNames).toEqual(["In progress", "To do", "Done"]);
    expect(lastCommand(shell, "reorder_status")).toEqual({
      type: "reorder_status",
      status: TODO,
      between: [DOING, DONE],
    });
  });

  it("cannot move the first status up or the last down", async () => {
    seed();
    await renderApp("/settings/workflows/w1");
    await expect
      .element(page.getByRole("button", { name: "Move To do up", exact: true }))
      .toBeDisabled();
    await expect
      .element(page.getByRole("button", { name: "Move Done down", exact: true }))
      .toBeDisabled();
  });

  it("deletes a status once the status its items move to is chosen", async () => {
    const shell = seed();
    const item = node("i1", "task", "KEEL-1", "A task");
    item.status = DOING;
    shell.state.items.push(item);
    await renderApp("/settings/workflows/w1");
    await pickFromMenu("In progress", "Delete");

    const confirm = page.getByRole("button", { name: "Delete status", exact: true });
    await expect.element(confirm).toBeDisabled();
    expect(shell.callsOf("core_execute:delete_status")).toHaveLength(0);

    await page.getByRole("combobox", { name: "Move items to", exact: true }).click();
    // The status being deleted is not offered as a target.
    expect(page.getByRole("option", { name: "In progress", exact: true }).elements()).toHaveLength(0);
    await page.getByRole("option", { name: "To do", exact: true }).click();
    await expect.element(confirm).toBeEnabled();
    await confirm.click();

    await expect.poll(statusNames).toEqual(["To do", "Done"]);
    expect(lastCommand(shell, "delete_status")).toEqual({
      type: "delete_status",
      status: DOING,
      move_items_to: TODO,
    });
    expect(item.status).toBe(TODO);
  });

  it("shows the refusal of the last to do or done status in the delete dialog", async () => {
    const shell = seed();
    const message = `status ${DONE} is the last live Done status`;
    shell.state.failNext.set("core_execute:delete_status", refuse({ kind: "validation", message }));
    await renderApp("/settings/workflows/w1");
    await pickFromMenu("Done", "Delete");
    await choose("Move items to", "To do");
    await page.getByRole("button", { name: "Delete status", exact: true }).click();

    const shown = page.getByRole("alertdialog").getByText(message, { exact: true });
    await expect.element(shown).toBeInTheDocument();
    await expect.poll(statusNames).toEqual(["To do", "In progress", "Done"]);
  });

  it("sends the delete again after a refusal once another status is chosen", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:delete_status",
      refuse({ kind: "validation", message: LAST_DONE }),
    );
    await renderApp("/settings/workflows/w1");
    await pickFromMenu("Done", "Delete");
    await choose("Move items to", "To do");
    await page.getByRole("button", { name: "Delete status", exact: true }).click();
    await expect.element(page.getByRole("alertdialog").getByText(LAST_DONE)).toBeInTheDocument();
    const target = page.getByRole("combobox", { name: "Move items to", exact: true });
    await expect.element(target).toHaveAttribute("aria-invalid", "true");

    await choose("Move items to", "In progress");
    await page.getByRole("button", { name: "Delete status", exact: true }).click();
    await expect.poll(() => shell.callsOf("core_execute:delete_status")).toHaveLength(2);
    expect(lastCommand(shell, "delete_status")).toEqual({
      type: "delete_status",
      status: DONE,
      move_items_to: DOING,
    });
  });

  it("sends the delete again with the same choice and shows the refusal again", async () => {
    const shell = seed();
    const refusal = refuse({ kind: "validation", message: LAST_DONE });
    shell.state.failNext.set("core_execute:delete_status", refusal);
    await renderApp("/settings/workflows/w1");
    await pickFromMenu("Done", "Delete");
    await choose("Move items to", "To do");
    await page.getByRole("button", { name: "Delete status", exact: true }).click();
    await expect.element(page.getByRole("alertdialog").getByText(LAST_DONE)).toBeInTheDocument();

    shell.state.failNext.set("core_execute:delete_status", refusal);
    await page.getByRole("button", { name: "Delete status", exact: true }).click();
    await expect.poll(() => shell.callsOf("core_execute:delete_status")).toHaveLength(2);
    await expect.element(page.getByRole("alertdialog").getByText(LAST_DONE)).toBeInTheDocument();
    await expect
      .element(page.getByRole("combobox", { name: "Move items to", exact: true }))
      .toHaveAttribute("aria-invalid", "true");
  });

  it("keeps the delete dialog open through Cancel and Escape until the answer, then closes", async () => {
    const shell = seed();
    const release = hold(shell, "delete_status");
    await renderApp("/settings/workflows/w1");
    await pickFromMenu("In progress", "Delete");
    await choose("Move items to", "Done");
    await page.getByRole("button", { name: "Delete status", exact: true }).click();

    const dialog = page.getByRole("alertdialog");
    await expect.element(page.getByRole("button", { name: "Cancel", exact: true })).toBeDisabled();
    await userEvent.keyboard("{Escape}");
    await settled();
    await expect.element(dialog).toBeInTheDocument();

    release();
    await expect.element(dialog).not.toBeInTheDocument();
    await expect.poll(statusNames).toEqual(["To do", "Done"]);
    expect(shell.callsOf("core_execute:delete_status")).toHaveLength(1);
  });

  it("lets the delete dialog be dismissed again once the command is refused", async () => {
    const shell = seed();
    shell.state.failNext.set("core_execute:delete_status", refuse({ kind: "validation", message: LAST_DONE }));
    const release = hold(shell, "delete_status");
    await renderApp("/settings/workflows/w1");
    await pickFromMenu("In progress", "Delete");
    await choose("Move items to", "Done");
    await page.getByRole("button", { name: "Delete status", exact: true }).click();
    await userEvent.keyboard("{Escape}");
    const dialog = page.getByRole("alertdialog");
    await settled();
    await expect.element(dialog).toBeInTheDocument();

    release();
    await expect.element(dialog.getByText(LAST_DONE)).toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Cancel", exact: true })).toBeEnabled();
    await userEvent.keyboard("{Escape}");
    await expect.element(dialog).not.toBeInTheDocument();
  });

  it("shows the refusal to move items to the status being deleted at the choice of the target", async () => {
    const shell = seed();
    const message = `the items of status ${DOING} cannot move to the status being deleted`;
    shell.state.failNext.set("core_execute:delete_status", refuse({ kind: "validation", message }));
    await renderApp("/settings/workflows/w1");
    await pickFromMenu("In progress", "Delete");
    await choose("Move items to", "Done");
    await page.getByRole("button", { name: "Delete status", exact: true }).click();

    const shown = page.getByText(message, { exact: true });
    await expect.element(shown).toBeInTheDocument();
    expect(
      shown.element().closest("[data-slot=field]")?.querySelector("[aria-label='Move items to']"),
    ).not.toBeNull();
    expect(statusNames()).toEqual(["To do", "In progress", "Done"]);
  });
});

describe("dismissing a rename or status dialog while its command runs", () => {
  const cancel = () => page.getByRole("button", { name: "Cancel", exact: true });

  async function tryToDismiss(dialog: ReturnType<typeof page.getByRole>) {
    await expect.element(cancel()).toBeDisabled();
    await expect.element(page.getByRole("button", { name: "Close", exact: true })).toBeDisabled();
    await userEvent.keyboard("{Escape}");
    await settled();
    await expect.element(dialog).toBeInTheDocument();
  }

  async function openRenameWorkflow() {
    await renderApp("/settings/workflows");
    await pickFromMenu("Bugs", "Rename");
    await page.getByRole("textbox", { name: "Workflow name", exact: true }).fill("Defects");
    return page.getByRole("dialog", { name: "Rename workflow" });
  }

  async function openAddStatus() {
    await renderApp("/settings/workflows/w1");
    await page.getByRole("button", { name: "Add status", exact: true }).click();
    await page.getByRole("textbox", { name: "Status name", exact: true }).fill("Review");
    return page.getByRole("dialog", { name: "Add status" });
  }

  async function openRenameStatus() {
    await renderApp("/settings/workflows/w1");
    await pickFromMenu("In progress", "Rename");
    await page.getByRole("textbox", { name: "Status name", exact: true }).fill("Doing");
    return page.getByRole("dialog", { name: "Rename status" });
  }

  it("keeps the rename workflow dialog open until the workflow is renamed", async () => {
    const shell = seed();
    const dialog = await openRenameWorkflow();
    const release = hold(shell, "rename_workflow");
    await page.getByRole("button", { name: "Rename", exact: true }).click();

    await tryToDismiss(dialog);
    release();
    await expect.element(dialog).not.toBeInTheDocument();
    await expect.element(page.getByRole("link", { name: "Defects", exact: true })).toBeInTheDocument();
    expect(shell.callsOf("core_execute:rename_workflow")).toHaveLength(1);
  });

  it("can dismiss the rename workflow dialog again once the command is refused", async () => {
    const shell = seed();
    const dialog = await openRenameWorkflow();
    shell.state.failNext.set(
      "core_execute:rename_workflow",
      refuse({ kind: "validation", message: DELETED_WORKFLOW }),
    );
    const release = hold(shell, "rename_workflow");
    await page.getByRole("button", { name: "Rename", exact: true }).click();

    await tryToDismiss(dialog);
    release();
    await expect.element(dialog.getByText(DELETED_WORKFLOW)).toBeInTheDocument();
    await expect.element(cancel()).toBeEnabled();
    await userEvent.keyboard("{Escape}");
    await expect.element(dialog).not.toBeInTheDocument();
  });

  it("keeps the add status dialog open until the status is added", async () => {
    const shell = seed();
    const dialog = await openAddStatus();
    const release = hold(shell, "add_status");
    await dialog.getByRole("button", { name: "Add status", exact: true }).click();

    await tryToDismiss(dialog);
    release();
    await expect.element(dialog).not.toBeInTheDocument();
    await expect.poll(statusNames).toEqual(["To do", "In progress", "Done", "Review"]);
    expect(shell.callsOf("core_execute:add_status")).toHaveLength(1);
  });

  it("can dismiss the add status dialog again once the command is refused", async () => {
    const shell = seed();
    const dialog = await openAddStatus();
    shell.state.failNext.set(
      "core_execute:add_status",
      refuse({ kind: "validation", message: DUPLICATE_DONE }),
    );
    const release = hold(shell, "add_status");
    await dialog.getByRole("button", { name: "Add status", exact: true }).click();

    await tryToDismiss(dialog);
    release();
    await expect.element(dialog.getByText(DUPLICATE_DONE)).toBeInTheDocument();
    await expect.element(cancel()).toBeEnabled();
    await userEvent.keyboard("{Escape}");
    await expect.element(dialog).not.toBeInTheDocument();
  });

  it("keeps the rename status dialog open until the status is renamed", async () => {
    const shell = seed();
    const dialog = await openRenameStatus();
    const release = hold(shell, "rename_status");
    await dialog.getByRole("button", { name: "Rename", exact: true }).click();

    await tryToDismiss(dialog);
    release();
    await expect.element(dialog).not.toBeInTheDocument();
    await expect.poll(statusNames).toEqual(["To do", "Doing", "Done"]);
    expect(shell.callsOf("core_execute:rename_status")).toHaveLength(1);
  });

  it("can dismiss the rename status dialog again once the command is refused", async () => {
    const shell = seed();
    const dialog = await openRenameStatus();
    shell.state.failNext.set(
      "core_execute:rename_status",
      refuse({ kind: "validation", message: DUPLICATE_DONE }),
    );
    const release = hold(shell, "rename_status");
    await dialog.getByRole("button", { name: "Rename", exact: true }).click();

    await tryToDismiss(dialog);
    release();
    await expect.element(dialog.getByText(DUPLICATE_DONE)).toBeInTheDocument();
    await expect.element(cancel()).toBeEnabled();
    await userEvent.keyboard("{Escape}");
    await expect.element(dialog).not.toBeInTheDocument();
  });
});

describe("in a read-only workspace", () => {
  it("lists the workflows with their projects and disables New workflow and the menu of each row", async () => {
    const shell = seed({ readOnly: true });
    await renderApp("/settings/workflows");
    await expect
      .element(page.getByRole("link", { name: "Default", exact: true }))
      .toHaveAccessibleDescription("Used by KEEL Keel");
    await expect.element(page.getByRole("link", { name: "Bugs", exact: true })).toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "New workflow", exact: true })).toBeDisabled();
    await expect.element(page.getByRole("button", { name: "Bugs actions", exact: true })).toBeDisabled();
    await expect.element(page.getByRole("button", { name: "Default actions", exact: true })).toBeDisabled();
    expect(shell.callsOf("core_execute")).toHaveLength(0);
  });

  it("shows the statuses on the workflow page with every control that changes them disabled", async () => {
    const shell = seed({ readOnly: true });
    await renderApp("/settings/workflows/w1");
    await expect.poll(statusNames).toEqual(["To do", "In progress", "Done"]);
    await expect.element(page.getByRole("button", { name: "Rename workflow", exact: true })).toBeDisabled();
    await expect.element(page.getByRole("button", { name: "Add status", exact: true })).toBeDisabled();
    for (const name of ["To do", "In progress", "Done"]) {
      await expect.element(page.getByRole("combobox", { name: `Category of ${name}`, exact: true })).toBeDisabled();
      await expect.element(page.getByRole("button", { name: `Move ${name} up`, exact: true })).toBeDisabled();
      await expect.element(page.getByRole("button", { name: `Move ${name} down`, exact: true })).toBeDisabled();
      await expect.element(page.getByRole("button", { name: `${name} actions`, exact: true })).toBeDisabled();
    }
    await expect.element(page.getByRole("radio", { name: "Any move allowed", exact: true })).toBeDisabled();
    await expect
      .element(page.getByRole("radio", { name: "Only the moves checked below", exact: true }))
      .toBeDisabled();
    await expect.element(page.getByRole("button", { name: "Save transitions", exact: true })).toBeDisabled();
    await expect.element(page.getByRole("button", { name: "Discard changes", exact: true })).toBeDisabled();
    expect(shell.callsOf("core_execute")).toHaveLength(0);
  });

  it("disables the allow-list's cells, which still show the moves", async () => {
    const shell = seed({ readOnly: true });
    const [flow] = shell.state.workflows;
    if (flow) flow.transitions = [[TODO, DOING]];
    await renderApp("/settings/workflows/w1");
    const cell = page.getByRole("checkbox", { name: "Allow moving from To do to In progress", exact: true });
    await expect.element(cell).toBeChecked();
    await expect.element(cell).toBeDisabled();
    await expect
      .element(page.getByRole("checkbox", { name: "Allow moving from Done to To do", exact: true }))
      .toBeDisabled();
    expect(shell.callsOf("core_execute")).toHaveLength(0);
  });
});

describe("a workflow without a live status of a required category", () => {
  /** Moves every live status of `categories` of the workflow `w1` to "In progress", as a merge can leave it. */
  function lack(shell: Shell, ...categories: string[]) {
    for (const status of shell.state.workflows[0]?.statuses ?? []) {
      if (categories.includes(status.category)) status.category = "in_progress";
    }
  }
  const textOf = (locator: { element: () => Element }) => locator.element().textContent ?? "";
  const alert = (title: string) => page.getByRole("alert").filter({ hasText: title });
  const anyAlert = () => page.getByText(/^No (To do|Done)( or Done)? status$/);
  const hint = (message: string) => page.getByText(message, { exact: false });
  const PAGE_HINT = "Warnings about this workflow could not be checked.";
  const LIST_HINT = "Warnings about the workflows could not be checked.";

  it("names a missing To do category, says what follows and how to fix it", async () => {
    const shell = seed();
    lack(shell, "todo");
    await renderApp("/settings/workflows/w1");
    const box = alert("No To do status");
    await expect.element(box).toBeInTheDocument();
    expect(textOf(box)).toContain(
      "Without a To do status, a new item has no status to start in unless one is chosen.",
    );
    expect(textOf(box)).toContain(
      "Add a status of this category, or change the category of an existing status",
    );
    expect(box.element().closest("[data-slot=settings-page]")).not.toBeNull();
    const alertBeforeStatuses = box
      .element()
      .compareDocumentPosition(document.querySelector("li[data-slot=settings-row]") as Element);
    expect(alertBeforeStatuses & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it("names a missing Done category", async () => {
    const shell = seed();
    lack(shell, "done");
    await renderApp("/settings/workflows/w1");
    const box = alert("No Done status");
    await expect.element(box).toBeInTheDocument();
    expect(textOf(box)).toContain("Without a Done status, no status marks an item as finished.");
    await expect.element(page.getByRole("button", { name: "Add a Done status…", exact: true })).toBeInTheDocument();
  });

  it("names both categories when both are missing, and the button starts with To do", async () => {
    const shell = seed();
    lack(shell, "todo", "done");
    await renderApp("/settings/workflows/w1");
    const box = alert("No To do or Done status");
    await expect.element(box).toBeInTheDocument();
    expect(textOf(box)).toContain("Without a To do status, a new item has no status to start in");
    expect(textOf(box)).toContain("Without a Done status, no status marks an item as finished.");
    await expect.element(page.getByRole("button", { name: "Add a To do status…", exact: true })).toBeInTheDocument();
    expect(page.getByRole("button", { name: "Add a Done status…" }).elements()).toHaveLength(0);
  });

  it("shows nothing when the workflow has both categories", async () => {
    const shell = seed();
    const { client } = await renderApp("/settings/workflows/w1");
    await expect.poll(statusNames).toEqual(["To do", "In progress", "Done"]);
    await expect.poll(() => shell.callsOf("core_query:markers").length).toBe(1);
    await answersDrawn(client);
    expect(anyAlert().elements()).toHaveLength(0);
    expect(page.getByRole("button", { name: /^Add a .* status…$/ }).elements()).toHaveLength(0);
  });

  it("opens the add dialog with the missing category chosen, and the alert goes once a status is added", async () => {
    const shell = seed();
    lack(shell, "todo", "done");
    await renderApp("/settings/workflows/w1");
    await page.getByRole("button", { name: "Add a To do status…", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "Add status" });
    await expect.element(dialog).toBeInTheDocument();
    await expect.element(dialog.getByRole("combobox", { name: "Category", exact: true })).toHaveTextContent("To do");
    await dialog.getByRole("textbox", { name: "Status name", exact: true }).fill("Backlog");
    await dialog.getByRole("button", { name: "Add status", exact: true }).click();

    expect(lastCommand(shell, "add_status")).toMatchObject({
      type: "add_status",
      workflow: "w1",
      name: "Backlog",
      category: "todo",
    });
    await expect.element(alert("No Done status")).toBeInTheDocument();
    await expect.element(alert("No To do or Done status")).not.toBeInTheDocument();
    await page.getByRole("button", { name: "Add a Done status…", exact: true }).click();
    await expect
      .element(page.getByRole("dialog", { name: "Add status" }).getByRole("combobox", { name: "Category", exact: true }))
      .toHaveTextContent("Done");
  });

  it("goes without a reload when a status is moved into the missing category", async () => {
    const shell = seed();
    lack(shell, "done");
    await renderApp("/settings/workflows/w1");
    await expect.element(alert("No Done status")).toBeInTheDocument();
    await choose("Category of In progress", "Done");
    await expect.element(alert("No Done status")).not.toBeInTheDocument();
    expect(lastCommand(shell, "set_status_category")).toMatchObject({ category: "done" });
  });

  it("keeps the add dialog's default category on the Add status button", async () => {
    const shell = seed();
    lack(shell, "todo");
    await renderApp("/settings/workflows/w1");
    await page.getByRole("button", { name: "Add status", exact: true }).click();
    await expect
      .element(page.getByRole("dialog").getByRole("combobox", { name: "Category", exact: true }))
      .toHaveTextContent("In progress");
  });

  it("disables the button in a read-only workspace", async () => {
    const shell = seed({ readOnly: true });
    lack(shell, "todo");
    await renderApp("/settings/workflows/w1");
    await expect.element(alert("No To do status")).toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Add a To do status…", exact: true })).toBeDisabled();
    expect(shell.callsOf("core_execute")).toHaveLength(0);
  });

  it("claims nothing while the markers load", async () => {
    const shell = seed();
    lack(shell, "todo");
    let release: () => void = () => {};
    shell.state.gates.set(
      "core_query:markers",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderApp("/settings/workflows/w1");
    await expect.poll(statusNames).toEqual(["To do", "In progress", "Done"]);
    await expect.poll(() => shell.callsOf("core_query:markers").length).toBe(1);
    expect(anyAlert().elements()).toHaveLength(0);
    expect(hint(PAGE_HINT).elements()).toHaveLength(0);
    release();
    await expect.element(alert("No To do status")).toBeInTheDocument();
  });

  it("says so and offers a retry when the markers cannot be read, on the page", async () => {
    const shell = seed();
    lack(shell, "todo");
    shell.state.failNext.set(
      "core_query:markers",
      refuse({ kind: "storage", message: "the index could not be read" }),
    );
    await renderApp("/settings/workflows/w1");
    await expect.element(hint(PAGE_HINT)).toBeInTheDocument();
    expect(anyAlert().elements()).toHaveLength(0);
    await page.getByRole("button", { name: "Try again", exact: true }).click();
    await expect.element(alert("No To do status")).toBeInTheDocument();
    await expect.element(hint(PAGE_HINT)).not.toBeInTheDocument();
  });

  it("marks the workflow in the list with a badge, and only that one", async () => {
    const shell = seed();
    lack(shell, "done");
    await renderApp("/settings/workflows");
    const badge = page.getByText("No Done status", { exact: true });
    await expect.element(badge).toBeInTheDocument();
    expect(badge.element().closest("li")?.textContent).toContain("Default");
    expect(page.getByText(/^No .* status$/).elements()).toHaveLength(1);
  });

  it("clears the badge in the list without a reload once the workflow is fixed", async () => {
    const shell = seed();
    lack(shell, "todo");
    const { router } = await renderApp("/settings/workflows");
    await expect.element(page.getByText("No To do status", { exact: true })).toBeInTheDocument();
    await router.navigate({ to: "/settings/workflows/$workflowId", params: { workflowId: "w1" } });
    await choose("Category of In progress", "To do");
    await expect.element(alert("No To do status")).not.toBeInTheDocument();
    await router.navigate({ to: "/settings/workflows" });
    await expect.element(page.getByRole("link", { name: "Default", exact: true })).toBeInTheDocument();
    expect(page.getByText(/^No .* status$/).elements()).toHaveLength(0);
  });

  it("shows no badge in the list without the marker", async () => {
    const shell = seed();
    const { client } = await renderApp("/settings/workflows");
    await expect.element(page.getByRole("link", { name: "Default", exact: true })).toBeInTheDocument();
    await expect.poll(() => shell.callsOf("core_query:markers").length).toBe(1);
    await answersDrawn(client);
    expect(page.getByText(/^No .* status$/).elements()).toHaveLength(0);
    expect(hint(LIST_HINT).elements()).toHaveLength(0);
  });

  it("says so and offers a retry when the markers cannot be read, in the list", async () => {
    const shell = seed();
    lack(shell, "todo");
    shell.state.failNext.set(
      "core_query:markers",
      refuse({ kind: "storage", message: "the index could not be read" }),
    );
    await renderApp("/settings/workflows");
    await expect.element(hint(LIST_HINT)).toBeInTheDocument();
    expect(page.getByText(/^No .* status$/).elements()).toHaveLength(0);
    await expect.element(page.getByRole("link", { name: "Default", exact: true })).toBeInTheDocument();
    await page.getByRole("button", { name: "Try again", exact: true }).click();
    await expect.element(page.getByText("No To do status", { exact: true })).toBeInTheDocument();
    await expect.element(hint(LIST_HINT)).not.toBeInTheDocument();
  });
});
