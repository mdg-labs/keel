import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node, refuse, workflow } from "@/test/mock-core";
// The popups of Base UI have no size rules without the stylesheet.
import "@/styles/globals.css";

type Shell = ReturnType<typeof installMockCore>;

const TODO = "s-todo";
const DOING = "s-doing";
const DONE = "s-done";
const OPEN = "b-open";
const CLOSED = "b-closed";

/**
 * A shell with the project `p1` that follows `w1` (To do, In progress, Done), and the workflow
 * `w2` "Bugs" (Open, Closed): two items on To do and one on Done, none on In progress.
 */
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
      { id: OPEN, name: "Open", category: "todo", color: "#6b7280" },
      { id: CLOSED, name: "Closed", category: "done", color: "#22c55e" },
    ]),
  );
  const [, bugs] = shell.state.workflows;
  if (bugs) bugs.name = "Bugs";
  for (const [id, status] of [
    ["i1", TODO],
    ["i2", TODO],
    ["i3", DONE],
  ] as const) {
    const item = node(id, "task", `KEEL-${id}`, `Task ${id}`);
    item.status = status;
    shell.state.items.push(item);
  }
  return shell;
}

/** The commands of the `core_execute` calls of `type`. */
function commandsOf(shell: Shell, type: string): unknown[] {
  return shell
    .callsOf(`core_execute:${type}`)
    .map((call) => (call.payload as { command: unknown }).command);
}

const SAME_WORKFLOW = "invalid: the project already follows this workflow";
const NO_MAPPING = `invalid: status ${DOING} is in use and has no mapping`;

const trigger = (name: string) => page.getByRole("combobox", { name, exact: true });
const confirm = () => page.getByRole("button", { name: "Change workflow", exact: true });

async function choose(name: string, option: string) {
  await trigger(name).click();
  await page.getByRole("option", { name: option, exact: true }).click();
}

async function openDialog() {
  await page.getByRole("button", { name: "Change workflow…", exact: true }).click();
  await expect.element(page.getByRole("dialog", { name: "Change workflow" })).toBeInTheDocument();
}

beforeEach(async () => {
  await page.viewport(1024, 768);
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

describe("the Workflow section of the project settings", () => {
  it("shows the workflow the project follows, linked to its page", async () => {
    seed();
    await renderApp("/projects/p1/settings");
    await expect
      .element(page.getByRole("link", { name: "Default", exact: true }))
      .toHaveAttribute("href", "/settings/workflows/w1");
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
    await renderApp("/projects/p1/settings");
    await expect.element(page.getByRole("status", { name: "Loading the workflow" })).toBeInTheDocument();
    release();
    await expect.element(page.getByRole("link", { name: "Default", exact: true })).toBeInTheDocument();
    expect(page.getByRole("status", { name: "Loading the workflow" }).elements()).toHaveLength(0);
  });

  it("shows the error with a retry, never a project without a workflow", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_query:list_workflows",
      refuse({ kind: "storage", message: "the index is unreadable" }),
    );
    await renderApp("/projects/p1/settings");
    await expect
      .element(page.getByText("The workflow could not be loaded", { exact: true }))
      .toBeInTheDocument();
    expect(page.getByText("No workflow", { exact: true }).elements()).toHaveLength(0);
    expect(page.getByRole("button", { name: "Change workflow…" }).elements()).toHaveLength(0);

    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(page.getByRole("link", { name: "Default", exact: true })).toBeInTheDocument();
  });
});

describe("the Change workflow dialog", () => {
  it("says that the switch cannot be undone with Ctrl+Z", async () => {
    seed();
    await renderApp("/projects/p1/settings");
    await openDialog();
    await expect
      .element(page.getByText(/cannot be undone with Ctrl\+Z/))
      .toBeInTheDocument();
  });

  it("lists the statuses in use, starts each from the same name then the same category, and sends the mapping", async () => {
    const shell = seed();
    await renderApp("/projects/p1/settings");
    await openDialog();

    await expect.element(page.getByText("To do", { exact: false }).first()).toBeInTheDocument();
    await expect.element(trigger("New status for To do")).toBeInTheDocument();
    await expect.element(trigger("New status for Done")).toBeInTheDocument();
    // In progress has no item: nothing to map.
    expect(trigger("New status for In progress").elements()).toHaveLength(0);
    await expect.element(confirm()).toBeDisabled();

    await choose("New workflow", "Bugs");
    // No status of the new workflow is named "To do" or "Done": the category decides.
    await expect.element(trigger("New status for To do")).toHaveTextContent("Open");
    await expect.element(trigger("New status for Done")).toHaveTextContent("Closed");
    expect(commandsOf(shell, "set_project_workflow")).toHaveLength(0);
    await expect.element(confirm()).toBeEnabled();

    await confirm().click();
    await expect.poll(() => commandsOf(shell, "set_project_workflow").length).toBe(1);
    expect(commandsOf(shell, "set_project_workflow")[0]).toEqual({
      type: "set_project_workflow",
      project: "p1",
      workflow: "w2",
      mapping: { [TODO]: OPEN, [DONE]: CLOSED },
    });
    await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
    await expect.element(page.getByRole("link", { name: "Bugs", exact: true })).toBeInTheDocument();
  });

  it("starts a status from the one of the same name, whatever the case", async () => {
    const shell = seed();
    const [, bugs] = shell.state.workflows;
    bugs?.statuses.push({
      id: "b-done",
      name: "DONE",
      category: "in_progress",
      color: "#22c55e",
      rank: "9",
      tombstone: null,
    });
    await renderApp("/projects/p1/settings");
    await openDialog();
    await choose("New workflow", "Bugs");
    await expect.element(trigger("New status for Done")).toHaveTextContent("DONE");
    await expect.element(trigger("New status for To do")).toHaveTextContent("Open");
  });

  it("cannot be confirmed while a status in use has no status to move to, and sends the one chosen", async () => {
    const shell = seed();
    const doing = node("i4", "task", "KEEL-4", "Task i4");
    doing.status = DOING;
    shell.state.items.push(doing);
    await renderApp("/projects/p1/settings");
    await openDialog();
    await choose("New workflow", "Bugs");

    // Neither the name nor the category of In progress is in the new workflow.
    await expect.element(trigger("New status for In progress")).toHaveTextContent("Choose a status");
    await expect.element(confirm()).toBeDisabled();

    await choose("New status for In progress", "Open");
    await expect.element(confirm()).toBeEnabled();
    await confirm().click();
    await expect.poll(() => commandsOf(shell, "set_project_workflow").length).toBe(1);
    expect(commandsOf(shell, "set_project_workflow")[0]).toEqual({
      type: "set_project_workflow",
      project: "p1",
      workflow: "w2",
      mapping: { [TODO]: OPEN, [DOING]: OPEN, [DONE]: CLOSED },
    });
  });

  it("keeps a status chosen by hand", async () => {
    const shell = seed();
    await renderApp("/projects/p1/settings");
    await openDialog();
    await choose("New workflow", "Bugs");
    await choose("New status for To do", "Closed");
    await expect.element(trigger("New status for To do")).toHaveTextContent("Closed");
    await confirm().click();
    await expect.poll(() => commandsOf(shell, "set_project_workflow").length).toBe(1);
    expect(commandsOf(shell, "set_project_workflow")[0]).toMatchObject({
      mapping: { [TODO]: CLOSED, [DONE]: CLOSED },
    });
  });

  it("counts the items of the project once per status of its workflow, one row each", async () => {
    const shell = seed();
    await renderApp("/projects/p1/settings");
    await openDialog();
    await expect.element(trigger("New status for To do")).toBeInTheDocument();
    const counted = shell
      .callsOf("core_query:items")
      .map((call) => (call.payload as { query: { filter: unknown; page: unknown } }).query);
    expect(counted).toHaveLength(3);
    for (const query of counted) {
      expect(query.page).toEqual({ limit: 1, offset: 0 });
    }
    expect(counted.map((query) => JSON.stringify(query.filter))).toEqual(
      [TODO, DOING, DONE].map((status) =>
        JSON.stringify({
          type: "and",
          value: [
            { type: "predicate", value: { type: "project", projects: ["p1"] } },
            { type: "predicate", value: { type: "kind", kinds: ["epic", "task", "subtask"] } },
            { type: "predicate", value: { type: "status", statuses: [status] } },
          ],
        }),
      ),
    );
    await expect.element(page.getByText("(2 items)", { exact: false })).toBeInTheDocument();
    await expect.element(page.getByText("(1 item)", { exact: false })).toBeInTheDocument();
  });

  it("shows a project without items with no row to map, and can be confirmed", async () => {
    const shell = seed();
    shell.state.items.length = 0;
    await renderApp("/projects/p1/settings");
    await openDialog();
    await expect
      .element(page.getByText("No item of this project has a status, so there is nothing to map.", { exact: true }))
      .toBeInTheDocument();
    await expect.element(confirm()).toBeDisabled();

    await choose("New workflow", "Bugs");
    await expect.element(confirm()).toBeEnabled();
    await confirm().click();
    await expect.poll(() => commandsOf(shell, "set_project_workflow").length).toBe(1);
    expect(commandsOf(shell, "set_project_workflow")[0]).toEqual({
      type: "set_project_workflow",
      project: "p1",
      workflow: "w2",
      mapping: {},
    });
    await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
  });

  it("says when there is no other workflow to switch to", async () => {
    const shell = seed();
    shell.state.workflows.pop();
    await renderApp("/projects/p1/settings");
    await openDialog();
    await expect
      .element(page.getByText(/There is no other workflow to switch to/))
      .toBeInTheDocument();
    await expect.element(confirm()).toBeDisabled();
  });

  it("shows a skeleton while the statuses in use are counted", async () => {
    const shell = seed();
    let release = () => {};
    shell.state.gates.set(
      "core_query:items",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderApp("/projects/p1/settings");
    await page.getByRole("button", { name: "Change workflow…", exact: true }).click();
    await expect
      .element(page.getByRole("status", { name: "Loading the statuses in use" }))
      .toBeInTheDocument();
    await expect.element(confirm()).toBeDisabled();
    release();
    await expect.element(trigger("New status for To do")).toBeInTheDocument();
    expect(page.getByRole("status", { name: "Loading the statuses in use" }).elements()).toHaveLength(0);
  });

  it("shows the error with a retry, never an empty list of statuses", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_query:items",
      refuse({ kind: "storage", message: "the index is unreadable" }),
    );
    await renderApp("/projects/p1/settings");
    await page.getByRole("button", { name: "Change workflow…", exact: true }).click();
    await expect
      .element(page.getByText("The statuses in use could not be loaded", { exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByText("the index is unreadable", { exact: true })).toBeInTheDocument();
    expect(
      page.getByText("No item of this project has a status, so there is nothing to map.").elements(),
    ).toHaveLength(0);
    await expect.element(confirm()).toBeDisabled();

    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(trigger("New status for To do")).toBeInTheDocument();
    await expect.element(trigger("New workflow")).toBeInTheDocument();
  });

  it("shows the core's refusal of a mapping that misses a status in use, and sends again", async () => {
    const shell = seed();
    await renderApp("/projects/p1/settings");
    await openDialog();
    await choose("New workflow", "Bugs");
    // An item moved to In progress since the dialog counted: the mapping no longer covers it.
    const late = node("i4", "task", "KEEL-4", "Task i4");
    late.status = DOING;
    shell.state.items.push(late);

    await confirm().click();
    await expect.element(page.getByRole("alert")).toHaveTextContent(NO_MAPPING);
    await expect.element(page.getByRole("dialog", { name: "Change workflow" })).toBeInTheDocument();
    await expect.element(confirm()).toBeEnabled();
    expect(commandsOf(shell, "set_project_workflow")).toHaveLength(1);

    shell.state.items.pop();
    await confirm().click();
    await expect.poll(() => commandsOf(shell, "set_project_workflow").length).toBe(2);
    await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
  });

  it("shows the core's refusal when the project already follows the workflow", async () => {
    const shell = seed();
    await renderApp("/projects/p1/settings");
    await openDialog();
    await choose("New workflow", "Bugs");
    // Another client switched the project to Bugs in the meantime.
    const [project] = shell.state.projects;
    if (project) project.workflow = "w2";

    await confirm().click();
    await expect.element(page.getByRole("alert")).toHaveTextContent(SAME_WORKFLOW);
    await expect.element(page.getByRole("dialog", { name: "Change workflow" })).toBeInTheDocument();
    expect(shell.state.items.map((item) => item.status)).toEqual([TODO, TODO, DONE]);
  });
});

describe("dismissing the Change workflow dialog while the command runs", () => {
  /** Holds the command until `release` is called. */
  function hold(shell: Shell) {
    let release: () => void = () => {};
    shell.state.gates.set(
      "core_execute:set_project_workflow",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    return () => release();
  }

  const cancel = () => page.getByRole("button", { name: "Cancel", exact: true });
  const dialog = () => page.getByRole("dialog", { name: "Change workflow" });

  async function tryToDismiss() {
    await expect.element(cancel()).toBeDisabled();
    await expect.element(page.getByRole("button", { name: "Close", exact: true })).toBeDisabled();
    await userEvent.keyboard("{Escape}");
    await new Promise((resolve) => setTimeout(resolve, 400));
    await expect.element(dialog()).toBeInTheDocument();
  }

  it("ignores Cancel, the close button and Escape until the command is answered, then closes", async () => {
    const shell = seed();
    await renderApp("/projects/p1/settings");
    await openDialog();
    await choose("New workflow", "Bugs");
    const release = hold(shell);
    await confirm().click();

    await tryToDismiss();
    release();
    await expect.element(dialog()).not.toBeInTheDocument();
    await expect.element(page.getByRole("link", { name: "Bugs", exact: true })).toBeInTheDocument();
    expect(commandsOf(shell, "set_project_workflow")).toHaveLength(1);
  });

  it("can be dismissed again once the command is refused", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:set_project_workflow",
      refuse({ kind: "validation", message: SAME_WORKFLOW }),
    );
    await renderApp("/projects/p1/settings");
    await openDialog();
    await choose("New workflow", "Bugs");
    const release = hold(shell);
    await confirm().click();

    await tryToDismiss();
    release();
    await expect.element(page.getByRole("alert")).toHaveTextContent(SAME_WORKFLOW);
    await expect.element(cancel()).toBeEnabled();
    await userEvent.keyboard("{Escape}");
    await expect.element(dialog()).not.toBeInTheDocument();
  });
});

describe("the Workflow section of the project settings in a read-only workspace", () => {
  it("shows the workflow of the project and disables the button that changes it", async () => {
    const shell = seed({ readOnly: true });
    await renderApp("/projects/p1/settings");
    await expect.element(page.getByRole("link", { name: "Default", exact: true })).toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Change workflow…", exact: true })).toBeDisabled();
    expect(shell.callsOf("core_execute")).toHaveLength(0);
  });
});

