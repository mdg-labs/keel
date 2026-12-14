import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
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

/** A shell with the workflow `w1` (three statuses, no allow-list) that the project `p1` follows. */
function seed(): Shell {
  const shell = installMockCore();
  const project = node("p1", "project", "KEEL", "Keel");
  project.workflow = "w1";
  shell.state.projects.push(project);
  shell.state.workflows.push(
    workflow("w1", [
      { id: TODO, name: "To do", category: "todo", color: "#6b7280" },
      { id: DOING, name: "In progress", category: "in_progress", color: "#3b82f6" },
      { id: DONE, name: "Done", category: "done", color: "#22c55e" },
    ]),
  );
  return shell;
}

/** The commands of the `core_execute` calls of `type`. */
function commandsOf(shell: Shell, type: string): unknown[] {
  return shell
    .callsOf(`core_execute:${type}`)
    .map((call) => (call.payload as { command: unknown }).command);
}

const cell = (from: string, to: string) =>
  page.getByRole("checkbox", { name: `Allow moving from ${from} to ${to}`, exact: true });
const anyMove = () => page.getByRole("radio", { name: "Any move allowed", exact: true });
const checkedMoves = () => page.getByRole("radio", { name: "Only the moves checked below", exact: true });
const save = () => page.getByRole("button", { name: "Save transitions", exact: true });
const discard = () => page.getByRole("button", { name: "Discard changes", exact: true });

const NOT_IN_WORKFLOW = "invalid: status s-gone is not in the workflow";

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

describe("the Transitions section of the workflow page", () => {
  it("shows any move allowed for a workflow without an allow-list, with no matrix", async () => {
    seed();
    await renderApp("/settings/workflows/w1");
    await expect.element(anyMove()).toBeChecked();
    await expect.element(checkedMoves()).not.toBeChecked();
    expect(page.getByRole("checkbox").elements()).toHaveLength(0);
    await expect.element(save()).toBeDisabled();
    await expect.element(discard()).toBeDisabled();
  });

  it("shows the allow-list of the workflow as the checked cells of the matrix", async () => {
    const shell = seed();
    const [flow] = shell.state.workflows;
    if (flow) flow.transitions = [[TODO, DOING]];
    await renderApp("/settings/workflows/w1");
    await expect.element(checkedMoves()).toBeChecked();
    await expect.element(cell("To do", "In progress")).toBeChecked();
    await expect.element(cell("In progress", "To do")).not.toBeChecked();
    await expect.element(cell("Done", "To do")).not.toBeChecked();
    expect(page.getByRole("checkbox").elements()).toHaveLength(6);
  });

  it("draws the matrix's headers with the status mark and name, and its cells 32 px high", async () => {
    const shell = seed();
    const [flow] = shell.state.workflows;
    if (flow) flow.transitions = [[TODO, DOING]];
    await renderApp("/settings/workflows/w1");
    await expect.element(checkedMoves()).toBeChecked();
    const table = page.getByRole("table", { name: "Allowed moves between statuses", exact: true });
    await expect.element(table).toBeInTheDocument();
    const heads = [...document.querySelectorAll("table thead th")];
    expect(heads.map((head) => head.textContent)).toEqual(["From \\ To", "To do", "In progress", "Done"]);
    for (const head of heads.slice(1)) {
      expect(head.querySelector("[data-slot=status-mark]")).not.toBeNull();
      expect(head.querySelector("[aria-hidden=true] [data-slot=status-mark]")).not.toBeNull();
    }
    const cells = [...document.querySelectorAll("table tbody td")];
    expect(cells).toHaveLength(9);
    for (const cellElement of cells) expect(cellElement.getBoundingClientRect().height).toBe(32);
    expect(cell("To do", "In progress").element()).toBeInTheDocument();
  });

  it("scrolls the matrix inside its section when the statuses do not fit", async () => {
    const shell = seed();
    const [flow] = shell.state.workflows;
    if (flow) {
      const template = flow.statuses[0];
      if (!template) throw new Error("the seed has statuses");
      for (let index = 0; index < 10; index += 1) {
        flow.statuses.push({
          ...template,
          id: `s-extra-${index}`,
          name: `A status with a long name ${index}`,
          rank: `z${index}`,
        });
      }
      flow.transitions = [[TODO, DOING]];
    }
    void shell;
    await renderApp("/settings/workflows/w1");
    await expect.element(checkedMoves()).toBeChecked();
    const container = document.querySelector("[data-slot=table-container]") as HTMLElement;
    expect(container.scrollWidth).toBeGreaterThan(container.clientWidth);
    expect(getComputedStyle(container).overflowX).toBe("auto");
    expect(document.documentElement.scrollWidth).toBeLessThanOrEqual(window.innerWidth);
  });

  it("starts the matrix from every move checked, and sends the pairs only on Save", async () => {
    const shell = seed();
    await renderApp("/settings/workflows/w1");
    await checkedMoves().click();
    await expect.element(cell("Done", "To do")).toBeChecked();
    await cell("Done", "To do").click();
    await cell("Done", "In progress").click();
    await expect.element(cell("Done", "To do")).not.toBeChecked();
    expect(commandsOf(shell, "set_transitions")).toHaveLength(0);

    await save().click();
    await expect.poll(() => commandsOf(shell, "set_transitions").length).toBe(1);
    expect(commandsOf(shell, "set_transitions")[0]).toEqual({
      type: "set_transitions",
      workflow: "w1",
      transitions: [
        [TODO, DOING],
        [TODO, DONE],
        [DOING, TODO],
        [DOING, DONE],
      ],
    });
    await expect.element(save()).toBeDisabled();
    await expect.element(cell("Done", "To do")).not.toBeChecked();
    await expect.element(cell("To do", "Done")).toBeChecked();
  });

  it("sends no allow-list when any move is allowed again, and only on Save", async () => {
    const shell = seed();
    const [flow] = shell.state.workflows;
    if (flow) flow.transitions = [[TODO, DOING]];
    await renderApp("/settings/workflows/w1");
    await anyMove().click();
    await expect.element(anyMove()).toBeChecked();
    expect(page.getByRole("checkbox").elements()).toHaveLength(0);
    expect(commandsOf(shell, "set_transitions")).toHaveLength(0);

    await save().click();
    await expect.poll(() => commandsOf(shell, "set_transitions").length).toBe(1);
    expect(commandsOf(shell, "set_transitions")[0]).toEqual({
      type: "set_transitions",
      workflow: "w1",
      transitions: null,
    });
    await expect.element(anyMove()).toBeChecked();
    await expect.element(save()).toBeDisabled();
  });

  it("sends an allow-list with no pair when every cell is unchecked", async () => {
    const shell = seed();
    const [flow] = shell.state.workflows;
    if (flow) flow.transitions = [[TODO, DOING]];
    await renderApp("/settings/workflows/w1");
    await cell("To do", "In progress").click();
    await save().click();
    await expect.poll(() => commandsOf(shell, "set_transitions").length).toBe(1);
    expect(commandsOf(shell, "set_transitions")[0]).toEqual({
      type: "set_transitions",
      workflow: "w1",
      transitions: [],
    });
    await expect.element(checkedMoves()).toBeChecked();
  });

  it("drops the changes that were not saved", async () => {
    const shell = seed();
    await renderApp("/settings/workflows/w1");
    await checkedMoves().click();
    await cell("To do", "Done").click();
    await discard().click();
    await expect.element(anyMove()).toBeChecked();
    expect(page.getByRole("checkbox").elements()).toHaveLength(0);
    await expect.element(save()).toBeDisabled();
    expect(commandsOf(shell, "set_transitions")).toHaveLength(0);
  });

  it("shows the core's refusal, keeps the draft and sends it again", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:set_transitions",
      refuse({ kind: "validation", message: NOT_IN_WORKFLOW }),
    );
    await renderApp("/settings/workflows/w1");
    await checkedMoves().click();
    await cell("To do", "Done").click();
    await save().click();
    await expect.element(page.getByRole("alert")).toHaveTextContent(NOT_IN_WORKFLOW);
    await expect.element(cell("To do", "Done")).not.toBeChecked();
    await expect.element(save()).toBeEnabled();

    await save().click();
    await expect.poll(() => commandsOf(shell, "set_transitions").length).toBe(2);
    await expect.element(save()).toBeDisabled();
    expect(page.getByRole("alert").elements()).toHaveLength(0);
  });

  it("disables the moves and the matrix while Save runs, and shows the saved allow-list", async () => {
    const shell = seed();
    let release = () => {};
    shell.state.gates.set(
      "core_execute:set_transitions",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderApp("/settings/workflows/w1");
    await checkedMoves().click();
    await cell("To do", "Done").click();
    await save().click();

    await expect.element(anyMove()).toBeDisabled();
    await expect.element(checkedMoves()).toBeDisabled();
    const boxes = page.getByRole("checkbox").elements();
    expect(boxes).toHaveLength(6);
    for (const checkbox of boxes) expect(checkbox.hasAttribute("data-disabled")).toBe(true);
    await expect.element(cell("To do", "In progress")).toBeDisabled();

    release();
    await expect.poll(() => commandsOf(shell, "set_transitions").length).toBe(1);
    await expect.element(save()).toBeDisabled();
    await expect.element(checkedMoves()).toBeEnabled();
    await expect.element(cell("To do", "Done")).not.toBeChecked();
    await expect.element(cell("To do", "In progress")).toBeEnabled();
  });

  it("enables the moves and the matrix again after a refusal, with the draft as it was", async () => {
    const shell = seed();
    let release = () => {};
    shell.state.gates.set(
      "core_execute:set_transitions",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    shell.state.failNext.set(
      "core_execute:set_transitions",
      refuse({ kind: "validation", message: NOT_IN_WORKFLOW }),
    );
    await renderApp("/settings/workflows/w1");
    await checkedMoves().click();
    await cell("To do", "Done").click();
    await save().click();
    await expect.element(cell("To do", "In progress")).toBeDisabled();

    release();
    await expect.element(page.getByRole("alert")).toHaveTextContent(NOT_IN_WORKFLOW);
    await expect.element(anyMove()).toBeEnabled();
    await expect.element(cell("To do", "In progress")).toBeEnabled();
    await expect.element(cell("To do", "Done")).not.toBeChecked();
    await expect.element(cell("To do", "In progress")).toBeChecked();
    await expect.element(save()).toBeEnabled();
  });

  it("shows no section, and no empty matrix, while the workflow fails to load", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_query:list_workflows",
      refuse({ kind: "storage", message: "the index is unreadable" }),
    );
    await renderApp("/settings/workflows/w1");
    await expect
      .element(page.getByText("The workflow could not be loaded", { exact: true }))
      .toBeInTheDocument();
    expect(page.getByRole("heading", { name: "Transitions", exact: true }).elements()).toHaveLength(0);

    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(anyMove()).toBeChecked();
  });
});
