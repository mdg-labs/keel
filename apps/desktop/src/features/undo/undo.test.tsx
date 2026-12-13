// The dialogs, menus and toasts are placed by the stylesheet; without it an inert backdrop can cover
// the page. With it the sidebar is hidden below the `md` breakpoint, so the tests run above it.
import "@/styles/globals.css";
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import { openWorkspace } from "@/lib/core";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node, person, PERSON, refuse, workflow } from "@/test/mock-core";
import { announceDestructive } from "./announce";
import { undoStack } from "./instance";

type Shell = ReturnType<typeof installMockCore>;

const undoKey = () => userEvent.keyboard("{Control>}z{/Control}");
const redoKey = () => userEvent.keyboard("{Control>}y{/Control}");
const redoShiftKey = () => userEvent.keyboard("{Control>}{Shift>}z{/Shift}{/Control}");

/** A workspace with the projects `p1` and `p2` and the task `i1`, whose panel `/?item=i1` opens. */
function seed(): Shell {
  const shell = installMockCore();
  const keel = node("p1", "project", "KEEL", "Keel");
  keel.workflow = "w1";
  shell.state.projects.push(keel, node("p2", "project", "WEB", "Website"));
  shell.state.workflows.push(
    workflow("w1", [{ id: "s-todo", name: "To do", category: "todo", color: "#6b7280" }]),
  );
  shell.state.people.push(person(PERSON, "Me"));
  const item = node("i1", "task", "KEEL-1", "Write the docs");
  item.status = "s-todo";
  shell.state.items.push(item);
  return shell;
}

/** Holds the answers of a call, keyed as in `state.gates`, until the returned function runs. */
function hold(shell: Shell, key: string) {
  let release = () => {};
  shell.state.gates.set(
    key,
    new Promise<void>((resolve) => {
      release = resolve;
    }),
  );
  return () => release();
}

const titles = (shell: Shell) =>
  shell
    .callsOf("core_execute:update_item")
    .map((call) => (call.payload as { command: { title?: string } }).command.title);

const title = () => page.getByRole("textbox", { name: "Title" });

/** Changes the title of the open item and leaves the field; returns once the answer was recorded. */
async function rename(to: string) {
  const recorded = undoStack.generation;
  await title().fill(to);
  await userEvent.keyboard("{Enter}");
  await expect.element(title()).toHaveValue(to);
  await expect.poll(() => undoStack.generation).toBeGreaterThan(recorded);
}

/** Lets a key that must not send anything have its chance to. */
const settle = () => new Promise((resolve) => setTimeout(resolve, 150));

const keel = () => page.getByRole("link", { name: "KEEL Keel", exact: true });
const website = () => page.getByRole("link", { name: "WEB Website", exact: true });

async function chooseFromMenu(link: ReturnType<typeof keel>, action: string) {
  await expect.element(link).toBeInTheDocument();
  await link.click({ button: "right" });
  await page.getByRole("menuitem", { name: action, exact: true }).click();
}

async function deleteProject(link: ReturnType<typeof keel>) {
  await chooseFromMenu(link, "Delete…");
  await page.getByRole("button", { name: "Delete project", exact: true }).click();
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

describe("undoing and redoing a title edit", () => {
  it("sends the inverse on Ctrl+Z, shows the old title after the refetch, and sends the redo on Ctrl+Y", async () => {
    const shell = seed();
    await renderApp("/?item=i1");
    await expect.element(title()).toHaveValue("Write the docs");
    await rename("Write better docs");

    await undoKey();
    await expect.element(title()).toHaveValue("Write the docs");
    expect(titles(shell)).toEqual(["Write better docs", "Write the docs"]);

    await redoKey();
    await expect.element(title()).toHaveValue("Write better docs");
    expect(titles(shell)).toEqual(["Write better docs", "Write the docs", "Write better docs"]);
  });

  it("redoes on Ctrl+Shift+Z as well", async () => {
    const shell = seed();
    await renderApp("/?item=i1");
    await rename("Write better docs");
    await undoKey();
    await expect.element(title()).toHaveValue("Write the docs");
    await redoShiftKey();
    await expect.element(title()).toHaveValue("Write better docs");
    expect(titles(shell)).toEqual(["Write better docs", "Write the docs", "Write better docs"]);
  });

  it("leaves Ctrl+Z to a focused input", async () => {
    const shell = seed();
    await renderApp("/?item=i1");
    await rename("Write better docs");
    await title().click();
    await undoKey();
    await settle();
    expect(titles(shell)).toEqual(["Write better docs"]);
  });

  it("does nothing on Ctrl+Z and Ctrl+Y while nothing was done", async () => {
    const shell = seed();
    await renderApp("/?item=i1");
    await expect.element(title()).toHaveValue("Write the docs");
    await undoKey();
    await redoKey();
    await settle();
    expect(shell.callsOf("core_execute:update_item")).toEqual([]);
    await expect.element(title()).toHaveValue("Write the docs");
  });

  it("clears the redo stack with a new command", async () => {
    const shell = seed();
    await renderApp("/?item=i1");
    await rename("One");
    await undoKey();
    await expect.element(title()).toHaveValue("Write the docs");
    await rename("Two");
    await redoKey();
    await settle();
    expect(titles(shell)).toEqual(["One", "Write the docs", "Two"]);
  });
});

describe("a run that is on its way", () => {
  it("ignores a second Ctrl+Z, and a Ctrl+Y, until the first has finished", async () => {
    const shell = seed();
    await renderApp("/?item=i1");
    await rename("One");
    await rename("Two");
    expect(titles(shell)).toEqual(["One", "Two"]);

    const release = hold(shell, "core_execute:update_item");
    await undoKey();
    await expect.poll(() => titles(shell)).toEqual(["One", "Two", "One"]);
    await undoKey();
    await redoKey();
    await settle();
    expect(titles(shell)).toEqual(["One", "Two", "One"]);

    release();
    await expect.element(title()).toHaveValue("One");
    // Only the first undo ran: the next one goes one step further back.
    shell.state.gates.clear();
    await undoKey();
    await expect.element(title()).toHaveValue("Write the docs");
    expect(titles(shell)).toEqual(["One", "Two", "One", "Write the docs"]);
  });
});

describe("an inverse the core refuses", () => {
  it("shows the core's message, drops the entry and leaves the screen usable", async () => {
    const shell = seed();
    await renderApp("/?item=i1");
    await rename("One");
    await rename("Two");

    shell.state.failNext.set(
      "core_execute:update_item",
      refuse({ kind: "validation", message: "invalid: item i1 is deleted" }),
    );
    await undoKey();
    const message = page.getByText("invalid: item i1 is deleted", { exact: true });
    await expect.element(message).toBeInTheDocument();
    await expect.element(page.getByText("Could not undo", { exact: true })).toBeInTheDocument();
    await expect.element(title()).toHaveValue("Two");

    // The refused entry is gone: the next undo goes back to the edit before it, and the screen works.
    await undoKey();
    await expect.element(title()).toHaveValue("Write the docs");
    expect(titles(shell)).toEqual(["One", "Two", "One", "Write the docs"]);
    await rename("Three");
    expect(titles(shell).at(-1)).toBe("Three");
  });

  it("shows a failure that is not the core's as well", async () => {
    const shell = seed();
    await renderApp("/?item=i1");
    await rename("One");
    shell.state.failNext.set("core_execute:update_item", () => {
      throw "the webview was lost";
    });
    await undoKey();
    await expect.element(page.getByText("Could not undo", { exact: true })).toBeInTheDocument();
    await expect
      .element(page.getByText(/The app could not run the command: the webview was lost/))
      .toBeInTheDocument();
  });
});

describe("the toast after a destructive action", () => {
  it("offers Undo after a project is deleted, and the action sends the inverse", async () => {
    const shell = seed();
    await renderApp();
    await deleteProject(website());
    await expect.element(page.getByText("Deleted Website", { exact: true })).toBeInTheDocument();
    await expect.element(website()).not.toBeInTheDocument();

    await page.getByRole("button", { name: "Undo", exact: true }).click();
    await expect.element(website()).toBeInTheDocument();
    expect(
      shell.callsOf("core_execute:restore_project").map((call) => call.payload),
    ).toEqual([{ command: { type: "restore_project", id: "p2" } }]);
    await expect
      .element(page.getByRole("button", { name: "Undo", exact: true }))
      .not.toBeInTheDocument();

    // The restore is the redo of the delete.
    await redoKey();
    await expect.element(website()).not.toBeInTheDocument();
  });

  it("goes away when other commands were run since, so its action cannot undo something else", async () => {
    const shell = seed();
    await renderApp();
    await deleteProject(website());
    await expect.element(page.getByRole("button", { name: "Undo", exact: true })).toBeInTheDocument();
    await deleteProject(keel());
    await expect.element(keel()).not.toBeInTheDocument();
    // The toast of the first delete is gone; the one of the second offers its own undo.
    await expect.element(page.getByText("Deleted Website", { exact: true })).not.toBeInTheDocument();
    await page.getByRole("button", { name: "Undo", exact: true }).click();
    await expect.element(keel()).toBeInTheDocument();
    expect(shell.callsOf("core_execute:restore_project").map((call) => call.payload)).toEqual([
      { command: { type: "restore_project", id: "p1" } },
    ]);
  });

  it("is a plain toast for a command that left no inverse, or none that was recorded", async () => {
    seed();
    await renderApp();
    await expect.element(keel()).toBeInTheDocument();
    const answer = {
      command_id: "c-none",
      change: { peer: "1", counter: 1 },
      version: "01",
      created: [],
      changed: [],
      inverse: null,
    };
    announceDestructive(answer, { title: "Nothing to undo" });
    await expect.element(page.getByText("Nothing to undo", { exact: true })).toBeInTheDocument();
    // An inverse the stack does not hold (it was not run through the app's commands) is no offer either.
    announceDestructive(
      { ...answer, command_id: "c-unknown", inverse: { type: "restore_project", id: "p2" } },
      { title: "Not recorded" },
    );
    await expect.element(page.getByText("Not recorded", { exact: true })).toBeInTheDocument();
    await expect
      .element(page.getByRole("button", { name: "Undo", exact: true }))
      .not.toBeInTheDocument();
  });
});

describe("a modal dialog", () => {
  it("makes undo unavailable while it is open", async () => {
    const shell = seed();
    await renderApp();
    await deleteProject(website());
    await expect.element(website()).not.toBeInTheDocument();

    await chooseFromMenu(keel(), "Delete…");
    const dialog = page.getByRole("alertdialog");
    await expect.element(dialog).toBeInTheDocument();
    await undoKey();
    await settle();
    expect(shell.callsOf("core_execute:restore_project")).toEqual([]);

    await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
    await expect.element(page.getByRole("alertdialog")).not.toBeInTheDocument();
    await undoKey();
    await expect.element(website()).toBeInTheDocument();
  });
});

describe("another workspace", () => {
  it("forgets what can be undone when the app switches to it", async () => {
    const shell = seed();
    shell.state.workspaces.push({
      id: "w2",
      dir: "C:\\data\\workspaces\\w2",
      name: "Second",
      read_only: false,
      problem: null,
    });
    await renderApp();
    await deleteProject(website());
    await expect.element(website()).not.toBeInTheDocument();

    await page.getByRole("button", { name: "My workspace", exact: true }).click();
    await page.getByRole("menuitem", { name: "Second", exact: true }).click();
    await expect.element(page.getByRole("button", { name: "Second", exact: true })).toBeInTheDocument();
    await undoKey();
    await redoKey();
    await settle();
    expect(shell.callsOf("core_execute:restore_project")).toEqual([]);
    expect(shell.callsOf("core_execute:delete_project")).toHaveLength(1);
  });

  it("does not record a command that was answered after the switch", async () => {
    const shell = seed();
    shell.state.workspaces.push({
      id: "w2",
      dir: "C:\\data\\workspaces\\w2",
      name: "Second",
      read_only: false,
      problem: null,
    });
    await renderApp();
    const release = hold(shell, "core_execute:delete_project");
    await chooseFromMenu(website(), "Delete…");
    await page.getByRole("button", { name: "Delete project", exact: true }).click();
    await expect.poll(() => shell.callsOf("core_execute:delete_project")).toHaveLength(1);

    // The dialog keeps the window while the command is on its way: the switch is made from code.
    await openWorkspace("w2");
    release();
    await expect.element(page.getByText("Deleted Website", { exact: true })).toBeInTheDocument();
    expect(undoStack.canUndo).toBe(false);
    await expect
      .element(page.getByRole("button", { name: "Undo", exact: true }))
      .not.toBeInTheDocument();
    await undoKey();
    await settle();
    expect(shell.callsOf("core_execute:restore_project")).toEqual([]);
  });
});

describe("the name of the workspace", () => {
  it("shows the old name again after a rename is undone", async () => {
    const shell = seed();
    await renderApp();
    const trigger = (name: string) => page.getByRole("button", { name, exact: true });
    await trigger("My workspace").click();
    await page.getByRole("menuitem", { name: "Rename workspace…", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "Rename workspace", exact: true });
    await dialog.getByRole("textbox", { name: "Name", exact: true }).fill("Renamed");
    await dialog.getByRole("button", { name: "Rename", exact: true }).click();
    await expect.element(trigger("Renamed")).toBeInTheDocument();
    await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();

    await undoKey();
    await expect.element(trigger("My workspace")).toBeInTheDocument();
    expect(shell.callsOf("core_execute:rename_workspace").map((call) => call.payload)).toEqual([
      { command: { type: "rename_workspace", name: "Renamed" } },
      { command: { type: "rename_workspace", name: "My workspace" } },
    ]);
  });
});
