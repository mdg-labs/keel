// What the app does when a write fails after its record reached the log: the command was made, or
// it cannot be told whether it was. The whole app on the mock core, which answers both as the
// shell does (`writeFails`).
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { toastManager } from "@/components/ui/toast";
import { renderApp } from "@/features/shell/render-app";
import { execute, openWorkspace } from "@/lib/core";
import { installMatchMedia } from "@/test/match-media";
import {
  installMockCore,
  node,
  PERSON,
  person,
  workflow,
  WRITE_FAILURE,
  type WriteFailure,
} from "@/test/mock-core";
import { setViewport } from "@/test/viewport";
import { undoSession, undoStack } from "./instance";

type Shell = ReturnType<typeof installMockCore>;

const MADE = "The change was made, but saving it failed";
const NOT_KNOWN = "It is not known whether the change was made";
const audit = { created_at: 0, created_by: PERSON, updated_at: 0, updated_by: PERSON };

/** The project `p1` with the task `i1`, a workflow and a select field with one option. */
function seed(): Shell {
  const shell = installMockCore();
  const keel = node("p1", "project", "KEEL", "Keel");
  keel.workflow = "w1";
  shell.state.projects.push(keel);
  shell.state.workflows.push(
    workflow("w1", [
      { id: "s-todo", name: "To do", category: "todo", color: "#6b7280" },
      { id: "s-done", name: "Done", category: "done", color: "#22c55e" },
    ]),
  );
  shell.state.people.push(person(PERSON, "Me"));
  shell.state.fields.push({
    id: "f1",
    name: "Severity",
    field_type: "single_select",
    options: [{ id: "o1", name: "Low", rank: "1", tombstone: null }],
    required: false,
    audit,
    tombstone: null,
  });
  const item = node("i1", "task", "KEEL-1", "Write the docs");
  item.status = "s-todo";
  shell.state.items.push(item);
  return shell;
}

/** The next call keyed `key` writes and then reports `failure`. */
function failWrite(shell: Shell, key: string, failure: WriteFailure) {
  shell.state.writeFails.set(key === "attachment_add" ? key : `core_execute:${key}`, failure);
}

const undoKey = () => userEvent.keyboard("{Control>}z{/Control}");
const redoKey = () => userEvent.keyboard("{Control>}y{/Control}");
const title = () => page.getByRole("textbox", { name: "Title" });
const text = (value: string) => page.getByText(value, { exact: true });
const button = (name: string) => page.getByRole("button", { name, exact: true });
const textbox = (name: string) => page.getByRole("textbox", { name, exact: true });
const dialog = (name: string) => page.getByRole("dialog", { name, exact: true });
const toastTitles = () =>
  [...document.querySelectorAll("[data-slot=toast-title]")].map((found) => found.textContent);
const alertText = () => page.getByRole("alert").query()?.textContent ?? "";
/** Lets what must not happen have its chance to. */
const settle = () => new Promise((resolve) => setTimeout(resolve, 150));

const executions = (shell: Shell) =>
  shell.calls.filter((call) => call.command === "core_execute").length;

/** Changes the title of the open item and leaves the field; returns once the answer was taken. */
async function rename(shell: Shell, to: string) {
  const sent = shell.callsOf("core_execute:update_item").length;
  await title().fill(to);
  await userEvent.keyboard("{Enter}");
  await expect.poll(() => shell.callsOf("core_execute:update_item").length).toBe(sent + 1);
  await expect.element(title()).toHaveValue(to);
}

/** Renames the item twice, the second write failing as `failure`. */
async function renameTwice(failure: WriteFailure) {
  const shell = seed();
  await renderApp("/?item=i1");
  await expect.element(title()).toHaveValue("Write the docs");
  const before = undoStack.generation;
  await rename(shell, "First");
  await expect.poll(() => undoStack.generation).toBeGreaterThan(before);
  failWrite(shell, "update_item", failure);
  await rename(shell, "Second");
  return shell;
}

beforeEach(async () => {
  await setViewport(1280, 800);
  installMatchMedia(false);
  window.localStorage.clear();
});

afterEach(async () => {
  toastManager.close();
  await cleanup();
  clearMocks();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  window.localStorage.clear();
});

describe("a change that was made although its write failed", () => {
  it("is said to be made with what failed, is shown, and is what the next undo takes back", async () => {
    const shell = await renameTwice("recovered");

    await expect.element(text(MADE)).toBeInTheDocument();
    await expect.element(text(WRITE_FAILURE)).toBeInTheDocument();
    expect(page.getByRole("alert").elements()).toHaveLength(0);

    await undoKey();
    await expect.element(title()).toHaveValue("First");
    expect(shell.state.items[0].title).toBe("First");
  });

  it("can be redone when it was an undo", async () => {
    const shell = await renameTwice("recovered");
    toastManager.close();
    failWrite(shell, "update_item", "recovered");

    await undoKey();
    await expect.element(title()).toHaveValue("First");
    await expect.element(text(MADE)).toBeInTheDocument();
    expect(toastTitles()).not.toContain("Could not undo");

    await redoKey();
    await expect.element(title()).toHaveValue("Second");
  });

  it("is what a dialog that offers to undo it counts as done", async () => {
    const shell = seed();
    await renderApp("/");
    const project = page.getByRole("link", { name: "KEEL Keel", exact: true });
    await project.click({ button: "right" });
    await page.getByRole("menuitem", { name: "Delete…", exact: true }).click();
    failWrite(shell, "delete_project", "recovered");

    await button("Delete project").click();

    await expect.element(page.getByRole("alertdialog")).not.toBeInTheDocument();
    await expect.element(text(MADE)).toBeInTheDocument();
    await expect.element(text("Deleted Keel")).toBeInTheDocument();
    await expect.element(project).not.toBeInTheDocument();
    await button("Undo").click();
    await expect.element(project).toBeInTheDocument();
  });

  it("is so for an attached file, which the next undo removes", async () => {
    const shell = seed();
    shell.state.openPath = ["C:\\files\\plan.pdf"];
    await renderApp("/?item=i1");
    failWrite(shell, "attachment_add", "recovered");

    await button("Add attachment").click();

    await expect.element(text(MADE)).toBeInTheDocument();
    await expect.element(button("Open plan.pdf")).toBeInTheDocument();
    expect(toastTitles()).not.toContain("Could not attach plan.pdf");
    await undoKey();
    await expect.element(button("Open plan.pdf")).not.toBeInTheDocument();
  });
});

describe("a change whose outcome is not known", () => {
  it("is said to be so, and neither undo nor redo takes back an older one", async () => {
    const shell = await renameTwice("unknown");

    await expect.element(text(NOT_KNOWN)).toBeInTheDocument();
    await expect.poll(alertText).toContain("it is not known whether the command was written");
    const sent = executions(shell);
    await title().element().blur();
    await undoKey();
    await redoKey();
    await settle();
    expect(executions(shell)).toBe(sent);
  });

  it.each([
    ["undo", "It is not known whether the change was undone"],
    ["redo", "It is not known whether the change was redone"],
  ])("leaves nothing to take back after an %s", async (direction, said) => {
    const shell = seed();
    await renderApp("/?item=i1");
    await expect.element(title()).toHaveValue("Write the docs");
    await rename(shell, "First");
    await rename(shell, "Second");
    await expect.poll(() => undoStack.canUndo).toBe(true);
    await title().element().blur();
    if (direction === "redo") {
      await undoKey();
      await expect.element(title()).toHaveValue("First");
    }
    failWrite(shell, "update_item", "unknown");

    await (direction === "undo" ? undoKey() : redoKey());

    await expect.element(text(said)).toBeInTheDocument();
    expect(toastTitles()).not.toContain(`Could not ${direction}`);
    const sent = executions(shell);
    await undoKey();
    await redoKey();
    await settle();
    expect(executions(shell)).toBe(sent);
  });

  it("is not said over another workspace for an undo that was answered after the switch", async () => {
    const shell = seed();
    shell.state.workspaces.push({
      id: "w2",
      dir: "C:\\data\\workspaces\\w2",
      name: "Second",
      read_only: false,
      problem: null,
    });
    await renderApp("/?item=i1");
    await expect.element(title()).toHaveValue("Write the docs");
    await rename(shell, "First");
    await expect.poll(() => undoStack.canUndo).toBe(true);
    await title().element().blur();
    let release = () => {};
    shell.state.gates.set("core_execute:update_item", new Promise<void>((resolve) => (release = resolve)));
    failWrite(shell, "update_item", "unknown");
    await undoKey();
    await expect.poll(() => shell.callsOf("core_execute:update_item").length).toBe(2);

    await openWorkspace("w2");
    release();
    await expect.poll(() => undoSession.busy).toBe(false);
    await settle();

    // The write was made and answered as unknown, which nothing says here.
    expect(shell.state.writeFails.size).toBe(0);
    expect(toastTitles()).toEqual([]);
    expect(undoStack.canUndo).toBe(false);
    expect(undoStack.canRedo).toBe(false);
  });

  it("is said once for an attached file, by its name", async () => {
    const shell = seed();
    shell.state.openPath = ["C:\\files\\plan.pdf"];
    await renderApp("/?item=i1");
    failWrite(shell, "attachment_add", "unknown");

    await button("Add attachment").click();

    await expect.element(text("It is not known whether plan.pdf was attached")).toBeInTheDocument();
    expect(toastTitles()).toEqual(["It is not known whether plan.pdf was attached"]);
  });

  it("reads the name of the workspace again, which the change may have been", async () => {
    const shell = seed();
    await renderApp("/");
    await expect.element(button("My workspace")).toBeInTheDocument();
    failWrite(shell, "rename_workspace", "unknown");

    await expect(execute({ type: "rename_workspace", name: "Renamed" })).rejects.toThrow(
      "it is not known whether",
    );

    await expect.element(button("Renamed")).toBeInTheDocument();
  });

  it("stays said when the workspace was closed by it", async () => {
    const shell = seed();
    await renderApp("/?item=i1");
    await expect.element(title()).toHaveValue("Write the docs");
    failWrite(shell, "update_item", "unknown_closed");

    await title().fill("Second");
    await userEvent.keyboard("{Enter}");

    await expect.element(text("The workspace could not be opened")).toBeInTheDocument();
    await expect.element(text(NOT_KNOWN)).toBeInTheDocument();
    // The window says what closed the workspace, not what a later read of a closed one answers.
    await settle();
    expect(text("the workspace is closed").elements()).toHaveLength(0);
  });
});

describe("a form that would add a second thing, after a write whose outcome is not known", () => {
  it.each([
    {
      form: "New item",
      path: "/?item=i1",
      command: "create_item",
      async send() {
        await button("Add child").click();
        await textbox("Title").last().fill("A part");
        return () => button("Create item").click();
      },
    },
    {
      form: "New project",
      path: "/",
      command: "create_project",
      async send() {
        await button("New project").first().click();
        await textbox("Name").fill("Website");
        return () => button("Create project").click();
      },
    },
    {
      form: "Save view",
      path: "/projects/p1/list?sort=due_date",
      command: "create_view",
      async send() {
        await button("Save view").click();
        await textbox("Name").fill("Mine");
        return () => dialog("Save view").getByRole("button", { name: "Save view" }).click();
      },
    },
    {
      form: "New person",
      path: "/settings/people",
      command: "create_person",
      async send() {
        await button("Add person").click();
        await textbox("Name").fill("Ada Lovelace");
        return () => button("Create person").click();
      },
    },
    {
      form: "New field",
      path: "/settings/fields",
      command: "create_field",
      async send() {
        await button("New field").click();
        await textbox("Field name").fill("Customer");
        return () => button("Create field").click();
      },
    },
    {
      form: "New workflow",
      path: "/settings/workflows",
      command: "create_workflow",
      async send() {
        await button("New workflow").click();
        await textbox("Workflow name").fill("Bugs");
        return () => button("Create workflow").click();
      },
    },
    {
      form: "Add status",
      path: "/settings/workflows/w1",
      command: "add_status",
      async send() {
        await button("Add status").first().click();
        await textbox("Status name").fill("Review");
        return () => dialog("Add status").getByRole("button", { name: "Add status" }).click();
      },
    },
  ])("closes the $form dialog", async ({ form, path, command, send }) => {
    const shell = seed();
    await renderApp(path);
    const submit = await send();
    await expect.element(dialog(form)).toBeInTheDocument();
    failWrite(shell, command, "unknown");

    await submit();

    await expect.element(text(NOT_KNOWN)).toBeInTheDocument();
    await expect.element(dialog(form)).not.toBeInTheDocument();
    expect(shell.callsOf(`core_execute:${command}`)).toHaveLength(1);
  });

  it.each([
    {
      field: "New option name",
      path: "/settings/fields/f1",
      command: "add_field_option",
      async open() {},
    },
    {
      field: "New task title",
      path: "/projects/p1/list",
      command: "create_item",
      async open() {},
    },
    {
      field: "New task title in To do",
      path: "/projects/p1/board",
      command: "create_item",
      async open() {
        await button("Add task to To do").click();
      },
    },
  ])("empties $field, so that Enter does not send it again", async ({ field, path, command, open }) => {
    const shell = seed();
    await renderApp(path);
    await open();
    await textbox(field).fill("Again");
    failWrite(shell, command, "unknown");

    await userEvent.keyboard("{Enter}");

    await expect.poll(alertText).toContain('It is not known whether "Again" was added');
    await expect.element(textbox(field)).toHaveValue("");
    await textbox(field).click();
    await userEvent.keyboard("{Enter}");
    await settle();
    const sent = shell
      .callsOf(`core_execute:${command}`)
      .filter((call) => JSON.stringify(call.payload).includes('"Again"'));
    expect(sent).toHaveLength(1);
  });
});
