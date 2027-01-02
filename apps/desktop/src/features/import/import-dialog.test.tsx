// "Import from CSV…" in the whole app over a mock of the shell: the file dialog answers with a
// path of the mock, and no file is read. The viewport is above the `md` breakpoint, where the
// sidebar with the project menu shows.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import { installUpdate, checkForUpdates, resetUpdater } from "@/features/shell/updater";
import { olderWriterMessage, openWorkspace } from "@/lib/core";
import { WORKSPACE_INFO_KEY } from "@/lib/use-core";
import { installMatchMedia } from "@/test/match-media";
import { field, installMockCore, node, refuse, workflow, workspaceInfo } from "@/test/mock-core";
import { installMockUpdater } from "@/test/mock-updater";
import { resetImport } from "./import";

type Shell = ReturnType<typeof installMockCore>;

const FILE = "D:\\Imports\\garden.csv";

function seed(options: { readOnly?: boolean } = {}): Shell {
  const shell = installMockCore(options);
  const project = node("p1", "project", "KEEL", "Keel");
  project.workflow = "wf1";
  shell.state.projects.push(project, node("p2", "project", "WEB", "Website"));
  shell.state.workflows.push(
    workflow("wf1", [{ id: "s1", name: "To do", category: "todo", color: "gray" }]),
  );
  shell.state.fields.push(field("f1", "Bed", "text"));
  shell.state.openPath = FILE;
  shell.state.csvFiles.set(FILE, {
    header: ["title", "due", "Bed"],
    rows: [
      ["Plant beans", "2027-04-01", "north"],
      ["Water them", "", ""],
    ],
  });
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

const calls = (shell: Shell, command: string) =>
  shell.calls.filter((call) => call.command === command).map((call) => call.payload);

const text = (content: string) => page.getByText(content, { exact: true });
const menuItem = (name: RegExp) => page.getByRole("menuitem", { name });
const option = (name: RegExp) => page.getByRole("option", { name });
const dialog = () => page.getByRole("dialog", { name: "Import tasks from CSV" });
// A pattern: while the import runs the button's name has its spinner's in it.
const importButton = () => dialog().getByRole("button", { name: /^(Loading )?Import( Loading)?$/ });
const cancelButton = () => dialog().getByRole("button", { name: "Cancel" });
const targetOf = (position: number, column: string) =>
  dialog().getByRole("combobox", { name: `Target of column ${position}: ${column}` });
const problems = () => dialog().getByRole("group", { name: /problem/ });
const preview = () => dialog().getByRole("group", { name: "Preview" });

async function openMenu(link = "KEEL Keel") {
  const project = page.getByRole("link", { name: link, exact: true });
  await expect.element(project).toBeInTheDocument();
  await project.click({ button: "right" });
}

async function startFromMenu() {
  await renderApp("/projects/p1/list");
  await openMenu();
  await menuItem(/Import from CSV…/).click();
  await expect.element(dialog()).toBeInTheDocument();
}

async function choose(position: number, column: string, target: string) {
  await targetOf(position, column).click();
  await page.getByRole("option", { name: target, exact: true }).click();
}

async function openPalette() {
  await userEvent.keyboard("{Control>}k{/Control}");
  await expect
    .element(page.getByRole("combobox", { name: "Search items or run a command" }))
    .toHaveFocus();
}

beforeEach(async () => {
  await page.viewport(1280, 800);
  installMatchMedia(false);
  window.localStorage.clear();
  resetImport();
  resetUpdater();
});

afterEach(async () => {
  await cleanup();
  clearMocks();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  window.localStorage.clear();
});

describe("Import from CSV", () => {
  it("asks for a CSV file from the project menu and shows its columns, targets and first rows", async () => {
    const shell = seed();
    await startFromMenu();

    await expect.element(text("Creates tasks in Keel from garden.csv.")).toBeInTheDocument();
    expect(calls(shell, "plugin:dialog|open")).toEqual([
      {
        options: {
          title: "Import tasks from CSV",
          filters: [{ name: "CSV", extensions: ["csv"] }],
          multiple: false,
          directory: false,
        },
      },
    ]);
    expect(calls(shell, "import_csv_plan")).toEqual([{ path: FILE, project: "p1", mapping: [] }]);
    await expect.element(targetOf(1, "title")).toHaveTextContent("Title");
    await expect.element(targetOf(2, "due")).toHaveTextContent("Due date");
    await expect.element(targetOf(3, "Bed")).toHaveTextContent("Bed");
    await expect.element(preview().getByRole("cell", { name: "Plant beans" })).toBeInTheDocument();
    await expect.element(preview().getByRole("cell", { name: "north" })).toBeInTheDocument();
    await expect
      .element(text("The first 2 of 2 rows, as they would be created."))
      .toBeInTheDocument();
    await expect.element(importButton()).toBeEnabled();
  });

  it("does nothing when the file dialog is closed without a file", async () => {
    const shell = seed();
    shell.state.openPath = null;
    await renderApp("/projects/p1/list");
    await openMenu();
    await menuItem(/Import from CSV…/).click();

    await expect.poll(() => calls(shell, "plugin:dialog|open")).toHaveLength(1);
    await expect.element(dialog()).not.toBeInTheDocument();
    expect(calls(shell, "import_csv_plan")).toEqual([]);
  });

  it("is offered by the command palette for the open project", async () => {
    const shell = seed();
    await renderApp("/projects/p2/list");
    await openPalette();
    await option(/Import from CSV…/).click();

    await expect.element(text("Creates tasks in Website from garden.csv.")).toBeInTheDocument();
    expect(calls(shell, "import_csv_plan")).toEqual([{ path: FILE, project: "p2", mapping: [] }]);
  });

  it("plans again when a column's target is changed, and sends the columns changed by their place", async () => {
    const shell = seed();
    await startFromMenu();

    await choose(3, "Bed", "Ignore");
    await expect
      .poll(() => calls(shell, "import_csv_plan").at(-1))
      .toEqual({ path: FILE, project: "p1", mapping: [{ position: 2, column: "Bed", target: "" }] });
    await expect.element(preview().getByRole("cell", { name: "north" })).not.toBeInTheDocument();

    await choose(2, "due", "Start date");
    await expect
      .poll(() => calls(shell, "import_csv_plan").at(-1))
      .toEqual({
        path: FILE,
        project: "p1",
        mapping: [
          { position: 1, column: "due", target: "start" },
          { position: 2, column: "Bed", target: "" },
        ],
      });
    await expect.element(targetOf(2, "due")).toHaveTextContent("Start date");
    await expect.element(targetOf(3, "Bed")).toHaveTextContent("Ignore");

    await choose(3, "Bed", "Bed");
    await expect
      .poll(() => calls(shell, "import_csv_plan").at(-1))
      .toMatchObject({ mapping: [{ position: 1 }, { position: 2, target: "field:f1" }] });

    await expect.element(importButton()).toBeEnabled();
    await importButton().click();
    await expect.element(text("2 tasks created")).toBeInTheDocument();
    expect(calls(shell, "import_csv_apply")).toEqual([
      {
        path: FILE,
        project: "p1",
        mapping: [
          { position: 1, column: "due", target: "start" },
          { position: 2, column: "Bed", target: "field:f1" },
        ],
      },
    ]);
    expect(shell.state.items.map((item) => item.start_date)).toEqual(["2027-04-01", null]);
  });

  it("previews each row's priority, and sets an ignored column back to Priority", async () => {
    const shell = seed();
    shell.state.csvFiles.set(FILE, {
      header: ["title", "priority"],
      rows: [
        ["Plant beans", " HIGH "],
        ["Water them", ""],
      ],
    });
    await startFromMenu();
    const high = preview().getByRole("cell", { name: "High", exact: true });

    await expect.element(targetOf(2, "priority")).toHaveTextContent("Priority");
    await expect.element(high).toBeInTheDocument();
    expect(high.element().querySelector("[data-priority=high]")).not.toBeNull();

    await choose(2, "priority", "Ignore");
    await expect.element(high).not.toBeInTheDocument();

    await choose(2, "priority", "Priority");
    await expect
      .poll(() => calls(shell, "import_csv_plan").at(-1))
      .toEqual({
        path: FILE,
        project: "p1",
        mapping: [{ position: 1, column: "priority", target: "priority" }],
      });
    await expect.element(targetOf(2, "priority")).toHaveTextContent("Priority");
    await expect.element(high).toBeInTheDocument();
  });

  it("offers Priority for a column of another name", async () => {
    const shell = seed();
    shell.state.csvFiles.set(FILE, {
      header: ["title", "Urgency"],
      rows: [["Plant beans", "urgent"]],
    });
    await startFromMenu();

    await choose(2, "Urgency", "Priority");

    await expect
      .element(preview().getByRole("cell", { name: "Urgent", exact: true }))
      .toBeInTheDocument();
  });

  it("creates each task with the priority the preview showed for its row", async () => {
    const shell = seed();
    shell.state.csvFiles.set(FILE, {
      header: ["title", "priority"],
      rows: [
        ["Plant beans", "high"],
        ["Water them", ""],
        ["Mend the fence", "Urgent"],
      ],
    });
    await startFromMenu();
    await importButton().click();
    await expect.element(text("3 tasks created")).toBeInTheDocument();

    expect(shell.state.items.map((item) => [item.title, item.priority])).toEqual([
      ["Plant beans", "high"],
      ["Water them", null],
      ["Mend the fence", "urgent"],
    ]);
  });

  it("lists every problem with row, column and reason, and imports only once there is none", async () => {
    const shell = seed();
    shell.state.csvFiles.set(FILE, {
      header: ["name", "due"],
      rows: [["Plant beans", "in spring"]],
    });
    await startFromMenu();

    await expect.element(text("2 problems")).toBeInTheDocument();
    const rows = () =>
      problems()
        .getByRole("row")
        .elements()
        .slice(1)
        .map((row) => [...row.querySelectorAll("td")].map((cell) => cell.textContent));
    await expect.poll(rows).toEqual([
      ["1", "—", "no column is the title; choose Title for a column under Columns"],
      ["2", "due", '"in spring" is not a date YYYY-MM-DD'],
    ]);
    await expect.element(importButton()).toBeDisabled();
    await expect.element(preview().getByRole("cell", { name: "Problem" })).toBeInTheDocument();

    await choose(1, "name", "Title");
    await expect.element(text("1 problem")).toBeInTheDocument();
    await expect.element(importButton()).toBeDisabled();
    await choose(2, "due", "Ignore");
    await expect.element(problems()).not.toBeInTheDocument();
    await expect.element(importButton()).toBeEnabled();
  });

  it("points at the column control when the title column is ignored", async () => {
    seed();
    await startFromMenu();

    await choose(1, "title", "Ignore");

    await expect
      .element(
        text(
          "the import needs a title and this column is ignored; choose Title for it or for another column under Columns",
        ),
      )
      .toBeInTheDocument();
    await expect.element(importButton()).toBeDisabled();
  });

  it("says how many problems are not listed", async () => {
    const shell = seed();
    shell.state.csvFiles.set(FILE, {
      header: ["title", "due"],
      rows: Array.from({ length: 205 }, () => ["Task", "soon"]),
    });
    await startFromMenu();

    await expect.element(text("205 problems")).toBeInTheDocument();
    await expect.element(text("5 more are not listed.")).toBeInTheDocument();
    await expect.element(importButton()).toBeDisabled();
  });

  it("does not import a file without rows", async () => {
    const shell = seed();
    shell.state.csvFiles.set(FILE, { header: ["title"], rows: [] });
    await startFromMenu();

    await expect.element(text("The file has no rows to import")).toBeInTheDocument();
    await expect.element(importButton()).toBeDisabled();
  });

  it("draws what the file holds as text, however long", async () => {
    const shell = seed();
    const long = "x".repeat(200);
    shell.state.csvFiles.set(FILE, {
      header: ["title", long],
      rows: [['<img src="x" onerror="alert(1)">\nsecond line', "y"]],
    });
    await startFromMenu();

    await expect
      .element(preview().getByRole("cell", { name: /<img src="x" onerror="alert\(1\)">/ }))
      .toBeInTheDocument();
    await expect.element(targetOf(2, long)).toBeInTheDocument();
    const popup = dialog().element();
    expect(popup.querySelector("img")).toBeNull();
    expect(popup.getBoundingClientRect().width).toBeLessThanOrEqual(768);
    await expect
      .element(targetOf(2, long))
      .toSatisfy((trigger: Element) => {
        const box = trigger.getBoundingClientRect();
        return box.right <= popup.getBoundingClientRect().right;
      });
  });

  it("imports, closes, says how many tasks were created and shows them without a reload", async () => {
    seed();
    await startFromMenu();
    await importButton().click();

    await expect.element(text("2 tasks created")).toBeInTheDocument();
    await expect.element(dialog()).not.toBeInTheDocument();
    await expect.element(text("Plant beans")).toBeInTheDocument();
    await expect.element(text("Water them")).toBeInTheDocument();
  });

  it("is what the next undo takes back, not what was done before it", async () => {
    const shell = seed();
    await renderApp("/projects/p1/list");
    await openMenu();
    await menuItem(/Rename…/).click();
    await page.getByRole("textbox", { name: "Name" }).fill("Garden");
    await page.getByRole("button", { name: "Rename", exact: true }).click();
    await openMenu("KEEL Garden");
    await menuItem(/Import from CSV…/).click();
    await importButton().click();
    await expect.element(text("Plant beans")).toBeInTheDocument();

    const release = hold(shell, "core_execute:batch");
    (document.activeElement as HTMLElement | null)?.blur();
    await userEvent.keyboard("{Control>}z{/Control}");
    await expect.element(text("Undoing…")).toBeInTheDocument();
    release();

    await expect.element(text("Undoing…")).not.toBeInTheDocument();
    await expect.element(text("Plant beans")).not.toBeInTheDocument();
    expect(shell.state.items.every((item) => item.tombstone)).toBe(true);
    expect(shell.state.projects[0].title).toBe("Garden");
    expect(shell.callsOf("core_execute:rename_project")).toHaveLength(1);
  });

  /** Renames the project, imports into it and leaves the focus where Ctrl+Z is the app's. */
  async function importAfterRename() {
    await renderApp("/projects/p1/list");
    await openMenu();
    await menuItem(/Rename…/).click();
    await page.getByRole("textbox", { name: "Name" }).fill("Garden");
    await page.getByRole("button", { name: "Rename", exact: true }).click();
    await openMenu("KEEL Garden");
    await menuItem(/Import from CSV…/).click();
    await importButton().click();
  }

  async function pressUndo() {
    (document.activeElement as HTMLElement | null)?.blur();
    await userEvent.keyboard("{Control>}z{/Control}");
  }

  /** The footer's button of a report; the other one of this name is the dialog's cross. */
  const closeReport = () => dialog().getByRole("button", { name: "Close" }).last().click();

  /** A report stands in place of the dialog's content and offers nothing but closing. */
  async function expectNoSecondImport() {
    await expect.element(importButton()).not.toBeInTheDocument();
    await expect
      .element(dialog().getByRole("button", { name: "Check again" }))
      .not.toBeInTheDocument();
    await expect.element(cancelButton()).not.toBeInTheDocument();
    await expect.element(targetOf(1, "title")).not.toBeInTheDocument();
  }

  it("says what failed when the tasks were written all the same, offers no second import and undoes them", async () => {
    const shell = seed();
    shell.state.importWriteFails = "recovered";
    await importAfterRename();

    await expect
      .element(dialog().getByText("2 tasks created, but the write reported an error"))
      .toBeInTheDocument();
    await expect.element(dialog().getByText("0.seg: an injected failure")).toBeInTheDocument();
    await expectNoSecondImport();

    await closeReport();
    await expect.element(dialog()).not.toBeInTheDocument();
    await expect.element(text("Plant beans")).toBeInTheDocument();
    await pressUndo();
    await expect.element(text("Plant beans")).not.toBeInTheDocument();
    expect(shell.state.items.every((item) => item.tombstone)).toBe(true);
    expect(shell.state.projects[0].title).toBe("Garden");
  });

  it("does not offer an import again, nor undo something older, when it cannot tell whether it was written", async () => {
    const shell = seed();
    shell.state.importWriteFails = "unknown";
    await importAfterRename();

    await expect
      .element(dialog().getByText("It is not known whether the tasks were created"))
      .toBeInTheDocument();
    await expect
      .element(dialog().getByText(/Look in Garden before you import the file again\./))
      .toBeInTheDocument();
    await expect.element(dialog().getByText(/an injected failure/)).toBeInTheDocument();
    await expectNoSecondImport();

    await closeReport();
    await expect.element(dialog()).not.toBeInTheDocument();
    await pressUndo();
    // Long enough for an undo to be sent.
    await new Promise((resolve) => setTimeout(resolve, 300));
    expect(shell.state.projects[0].title).toBe("Garden");
    expect(shell.callsOf("core_execute:rename_project")).toHaveLength(1);
    expect(shell.callsOf("core_execute:batch")).toEqual([]);
  });

  it("stays open and busy while it imports, and lets no shortcut through", async () => {
    const shell = seed();
    const release = hold(shell, "import_csv_apply");
    await startFromMenu();
    await importButton().click();

    await expect.element(importButton()).toBeDisabled();
    await expect.element(importButton()).toHaveAttribute("data-loading");
    await expect.element(cancelButton()).toBeDisabled();
    await expect.element(targetOf(1, "title")).toHaveAttribute("data-disabled");
    await userEvent.keyboard("{Escape}");
    await userEvent.keyboard("{Control>}k{/Control}");
    await expect.element(dialog()).toBeInTheDocument();
    await expect.element(page.getByRole("dialog", { name: "Command palette" })).not.toBeInTheDocument();
    expect(calls(shell, "import_csv_discard")).toEqual([]);

    release();
    await expect.element(text("2 tasks created")).toBeInTheDocument();
    await expect.element(dialog()).not.toBeInTheDocument();
  });

  it("shows the core's reason when the import fails, writes nothing, and checks the file again", async () => {
    const shell = seed();
    await startFromMenu();
    // Another program writes to the workspace after the preview.
    await shell.emitChange();
    await importButton().click();

    await expect
      .element(text("conflict: the workspace changed since the import was planned, so nothing is imported; plan it again"))
      .toBeInTheDocument();
    expect(shell.state.items).toEqual([]);
    await expect.element(importButton()).toBeDisabled();

    await dialog().getByRole("button", { name: "Check again" }).click();
    await expect.element(importButton()).toBeEnabled();
    await importButton().click();
    await expect.element(text("2 tasks created")).toBeInTheDocument();
    expect(shell.state.items).toHaveLength(2);
  });

  it("says why the import failed although a closed workspace takes the dialog with it", async () => {
    const shell = seed();
    await startFromMenu();
    await expect.element(importButton()).toBeEnabled();
    shell.state.failNext.set("import_csv_apply", () => {
      shell.state.closed = true;
      throw { kind: "workspace_closed", message: "storage: the disk is gone", outcome_unknown: false };
    });
    await importButton().click();

    await expect.element(text("The import failed")).toBeInTheDocument();
    await expect.element(text("storage: the disk is gone")).toBeInTheDocument();
    await expect.element(dialog()).not.toBeInTheDocument();
  });

  it("does not say that the import failed when a closed workspace leaves that unknown", async () => {
    const shell = seed();
    await startFromMenu();
    await expect.element(importButton()).toBeEnabled();
    shell.state.writeFails.set("import_csv_apply", "unknown_closed");
    await importButton().click();

    await expect.element(text("It is not known whether the tasks were created")).toBeInTheDocument();
    await expect.element(dialog()).not.toBeInTheDocument();
    expect(text("The import failed").elements()).toHaveLength(0);
  });

  it("imports nothing once the open workspace has become read-only, and says why", async () => {
    seed();
    const { client } = await renderApp("/projects/p1/list");
    await openMenu();
    await menuItem(/Import from CSV…/).click();
    await expect.element(importButton()).toBeEnabled();
    client.setQueryData(WORKSPACE_INFO_KEY, workspaceInfo(true));

    await expect.element(importButton()).toBeDisabled();
    await expect
      .element(dialog().getByText(/was written by a newer version of Keel/))
      .toBeInTheDocument();
  });

  it("shows why a file cannot be read, and tries again", async () => {
    const shell = seed();
    const file = shell.state.csvFiles.get(FILE)!;
    shell.state.csvFiles.delete(FILE);
    await startFromMenu();

    await expect.element(text("The file could not be read")).toBeInTheDocument();
    await expect.element(dialog().getByText(/cannot read D:\\Imports\\garden.csv/)).toBeInTheDocument();
    await expect.element(importButton()).toBeDisabled();

    shell.state.csvFiles.set(FILE, file);
    await dialog().getByRole("button", { name: "Try again" }).click();
    await expect.element(importButton()).toBeEnabled();
  });

  it("shows why the fields cannot be loaded rather than offering none, and loads them again", async () => {
    const shell = seed();
    const fail = () => {
      shell.state.failNext.set("core_query:list_fields", fail);
      refuse({ kind: "storage", message: "the disk is gone" })();
      throw new Error("unreachable");
    };
    shell.state.failNext.set("core_query:list_fields", fail);
    await renderApp("/projects/p2/list");
    await openPalette();
    await option(/Import from CSV…/).click();

    await expect.element(dialog().getByText("The fields could not be loaded")).toBeInTheDocument();
    await expect.element(dialog().getByText("the disk is gone").first()).toBeInTheDocument();
    await expect.element(targetOf(1, "title")).not.toBeInTheDocument();

    shell.state.failNext.delete("core_query:list_fields");
    await dialog().getByRole("button", { name: "Try again" }).click();
    await expect.element(targetOf(1, "title")).toBeInTheDocument();
  });

  it("shows why the file dialog could not be opened", async () => {
    const shell = seed();
    shell.state.failNext.set("plugin:dialog|open", () => {
      throw "no dialog";
    });
    await renderApp("/projects/p1/list");
    await openMenu();
    await menuItem(/Import from CSV…/).click();

    await expect.element(text("The file dialog could not be opened")).toBeInTheDocument();
    await expect.element(dialog().getByText("no dialog")).toBeInTheDocument();
    await dialog().getByRole("button", { name: "Try again" }).click();
    await expect.element(targetOf(1, "title")).toBeInTheDocument();
  });

  it("waits for the answer of the last choice, not of one before it", async () => {
    const shell = seed();
    await startFromMenu();
    const answerFirst = hold(shell, "import_csv_plan");

    await choose(3, "Bed", "Ignore");
    await expect.element(text("Checking the file again…")).toBeInTheDocument();
    await expect.element(importButton()).toBeDisabled();
    await expect.poll(() => calls(shell, "import_csv_plan")).toHaveLength(2);
    await choose(2, "due", "Ignore");
    const answerSecond = hold(shell, "import_csv_plan");
    answerFirst();

    // The second plan is on its way, so the first one's answer does not end the check.
    await expect.poll(() => calls(shell, "import_csv_plan")).toHaveLength(3);
    await expect.element(text("Checking the file again…")).toBeInTheDocument();
    await expect.element(importButton()).toBeDisabled();
    answerSecond();

    await expect.element(text("Checking the file again…")).not.toBeInTheDocument();
    await expect.element(targetOf(2, "due")).toHaveTextContent("Ignore");
    await expect.element(importButton()).toBeEnabled();
  });

  it("drops the shell's plan when the dialog is closed", async () => {
    const shell = seed();
    await startFromMenu();
    await expect.element(importButton()).toBeEnabled();
    await cancelButton().click();

    await expect.element(dialog()).not.toBeInTheDocument();
    await expect.poll(() => calls(shell, "import_csv_discard")).toHaveLength(1);
    expect(shell.state.importPlan).toBeNull();
    expect(shell.state.items).toEqual([]);
  });

  it("closes when the app switches to another workspace", async () => {
    const shell = seed();
    shell.state.workspaces.push({
      id: "w2",
      dir: "C:\\data\\workspaces\\w2",
      name: "Other",
      read_only: false,
      problem: null,
    });
    await startFromMenu();
    await openWorkspace("w2");

    await expect.element(dialog()).not.toBeInTheDocument();
    expect(calls(shell, "import_csv_apply")).toEqual([]);
  });

  it("is disabled in a workspace a newer Keel wrote, with the reason, in the menu and the palette", async () => {
    const shell = seed({ readOnly: true });
    await renderApp("/projects/p1/list");
    const saysWhy = (element: Element) =>
      element.textContent?.includes(
        "This workspace was written by a newer version of Keel and can only be read.",
      ) === true;
    await openMenu();

    await expect.element(menuItem(/Import from CSV…/)).toHaveAttribute("aria-disabled", "true");
    await expect.element(menuItem(/Import from CSV…/)).toSatisfy(saysWhy);
    // The exports only read.
    await expect.element(menuItem(/Export as CSV…/)).not.toHaveAttribute("aria-disabled");
    await userEvent.keyboard("{Escape}");

    await openPalette();
    await expect.element(option(/Import from CSV…/)).toHaveAttribute("aria-disabled", "true");
    await expect.element(option(/Import from CSV…/)).toSatisfy(saysWhy);
    expect(calls(shell, "plugin:dialog|open")).toEqual([]);
  });

  it("names the older Keel that holds the workspace", async () => {
    seed({ readOnly: true });
    const { client } = await renderApp("/projects/p1/list");
    await expect.element(page.getByRole("link", { name: "KEEL Keel", exact: true })).toBeInTheDocument();
    client.setQueryData(WORKSPACE_INFO_KEY, { ...workspaceInfo(true), older_writer: "mcp" });
    await openMenu();

    await expect
      .element(menuItem(/Import from CSV…/))
      .toSatisfy((item: Element) => item.textContent?.includes(olderWriterMessage("mcp")) === true);
    await expect.element(menuItem(/Import from CSV…/)).toHaveAttribute("aria-disabled", "true");
  });

  it("does not open while an update installs", async () => {
    const shell = seed();
    const updater = installMockUpdater();
    const release = updater.hold("plugin:updater|download");
    const { client } = await renderApp("/projects/p1/list");
    await checkForUpdates();
    const chosen = hold(shell, "plugin:dialog|open");
    await openMenu();
    await menuItem(/Import from CSV…/).click();
    await expect.poll(() => calls(shell, "plugin:dialog|open")).toHaveLength(1);
    // The update starts while the file is being chosen.
    void installUpdate(client);
    await expect.element(page.getByRole("dialog", { name: /Updating to Keel/ })).toBeInTheDocument();
    chosen();
    // Long enough for the chosen file to be planned and drawn.
    await new Promise((resolve) => setTimeout(resolve, 300));

    expect(calls(shell, "import_csv_plan")).toEqual([]);
    // Also a dialog under the update's, which hides it from the accessibility tree.
    expect(document.querySelectorAll("[data-slot=dialog-popup]")).toHaveLength(1);
    release();
  });
});
