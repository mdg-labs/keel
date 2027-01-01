// Where the focus goes when the "New item" dialog closes (docs/design.md section 6.10): to what had
// it when the dialog opened. The whole app is drawn, since the dialog is opened from a project view.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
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

const dialog = () => page.getByRole("dialog", { name: "New item", exact: true });
const titleField = () => page.getByRole("textbox", { name: "Title", exact: true });
const rowTitle = (name: string) => page.getByRole("button", { name, exact: true });

/** Renders the list and uses the due date popover of the first row, which leaves the focus on its button. */
async function openListAfterPopover() {
  const shell = seed();
  await renderApp("/projects/p1/list");
  const due = page.getByRole("row", { name: /KEEL-1 / }).getByRole("button", { name: /^Due date/ });
  await due.click();
  const calendar = page.getByRole("button", { name: /Next Month/ });
  await expect.element(calendar).toBeInTheDocument();
  await userEvent.keyboard("{Escape}");
  await expect.element(calendar).not.toBeInTheDocument();
  await expect.element(due).toHaveFocus();
  return shell;
}

const CLOSINGS = [
  ["Esc", () => userEvent.keyboard("{Escape}")],
  ["Cancel", () => page.getByRole("button", { name: "Cancel", exact: true }).click()],
  ["creating the item", () => userEvent.keyboard("A third{Enter}")],
] as const;

describe("closing the New item dialog after an earlier popover was used", () => {
  it.each(CLOSINGS)("by %s gives the focus back to the row `c` was pressed on", async (_name, close) => {
    await openListAfterPopover();
    (rowTitle("Task 2").element() as HTMLElement).focus();
    await expect.element(rowTitle("Task 2")).toHaveFocus();

    await userEvent.keyboard("c");
    await expect.element(titleField()).toHaveFocus();
    // The form has loaded, so that it can be submitted.
    await expect.element(page.getByRole("combobox", { name: /^Kind: / })).toBeInTheDocument();
    await close();

    await expect.element(dialog()).not.toBeInTheDocument();
    await expect.element(rowTitle("Task 2")).toHaveFocus();
  });

  it.each(CLOSINGS)("by %s gives the focus back to the toolbar's button", async (_name, close) => {
    await openListAfterPopover();
    const add = page.getByRole("button", { name: "New item", exact: true });

    await add.click();
    await expect.element(titleField()).toHaveFocus();
    await expect.element(page.getByRole("combobox", { name: /^Kind: / })).toBeInTheDocument();
    await close();

    await expect.element(dialog()).not.toBeInTheDocument();
    await expect.element(add).toHaveFocus();
  });
});
