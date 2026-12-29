// The menu, the dialogs and their backdrops are sized by the stylesheet; without it an inert
// backdrop can cover the page. With it the sidebar is hidden below the `md` breakpoint, so the
// tests run in a viewport above it.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import { undoStack } from "@/features/undo/instance";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, type MockBackup, node, refuse } from "@/test/mock-core";
import { resetRestore } from "./restore";

type Shell = ReturnType<typeof installMockCore>;

const FILE = "D:\\Backups\\home.keelbackup";
const OPEN_FOLDER = "C:\\data\\workspaces\\w1";
const SET_ASIDE = "C:\\data\\replaced\\w1-1";

/** A shell with the open workspace `w1`, and the file the open dialog answers with a backup of `backup`. */
function seed(backup: MockBackup = { id: "w5", name: "Garden" }): Shell {
  const shell = installMockCore();
  shell.state.projects.push(node("p1", "project", "KEEL", "Keel"));
  shell.state.backupFiles.set(FILE, backup);
  return shell;
}

const OPEN_WORKSPACE: MockBackup = { id: "w1", name: "My workspace" };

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

const restoreCalls = (shell: Shell) => calls(shell, "workspace_restore");

const trigger = (name = "My workspace") => page.getByRole("button", { name, exact: true });
const dialog = (name: string) => page.getByRole("dialog", { name, exact: true });
const text = (content: string) => page.getByText(content, { exact: true });

async function restoreFromSwitcher() {
  await trigger().click();
  await page.getByRole("menuitem", { name: "Restore from a backup…", exact: true }).click();
}

/** Leaves one command to undo and one to redo, as after two commands and one undo. */
function recordUndoAndRedo() {
  undoStack.record("first", { type: "delete_item", id: "i1" });
  undoStack.record("second", { type: "delete_item", id: "i2" });
  const undone = undoStack.takeUndo();
  if (undone) undoStack.pushRedo(undone.id, undone.command);
}

/** Waits out the exit transition of a dialog, so that a dialog that was dismissed is gone. */
function settled(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 400));
}

beforeEach(async () => {
  await page.viewport(1024, 768);
  installMatchMedia(false);
  window.localStorage.clear();
  resetRestore();
  undoStack.clear();
});

afterEach(async () => {
  await cleanup();
  clearMocks();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  window.localStorage.clear();
});

describe("restoring a workspace that is not there yet", () => {
  it("restores the chosen file from the switcher and opens the restored workspace", async () => {
    const shell = seed();
    const { router } = await renderApp("/projects/p1/list");
    await restoreFromSwitcher();

    await expect.element(trigger("Garden")).toBeInTheDocument();
    await expect.element(text("Workspace restored")).toBeInTheDocument();
    expect(restoreCalls(shell)).toEqual([{ path: FILE, setAsideExisting: false }]);
    expect(calls(shell, "workspace_open")).toEqual([{ id: "w5" }]);
    expect(router.state.location.pathname).toBe("/");
    // There is nothing to tell beyond that, so no dialog stays.
    await expect.element(dialog("Restoring the backup")).not.toBeInTheDocument();
    await expect.element(dialog("Restored Garden")).not.toBeInTheDocument();
    expect(calls(shell, "plugin:dialog|open")).toEqual([
      {
        options: {
          title: "Restore from a backup",
          filters: [{ name: "Keel backup", extensions: ["keelbackup"] }],
          multiple: false,
          directory: false,
        },
      },
    ]);
  });

  it("starts the open dialog in the folder of the backups Keel wrote itself, and a closed one ends there", async () => {
    const shell = seed();
    shell.state.backupsFolder = "C:\\data\\backups";
    shell.state.openPath = null;
    await renderApp();
    await restoreFromSwitcher();

    await expect.poll(() => calls(shell, "plugin:dialog|open")).toHaveLength(1);
    expect(calls(shell, "plugin:dialog|open")[0]).toMatchObject({
      options: { defaultPath: "C:\\data\\backups" },
    });
    // Only the next restore, of a chosen file, reaches the shell.
    shell.state.openPath = FILE;
    await restoreFromSwitcher();
    await expect.element(trigger("Garden")).toBeInTheDocument();
    expect(restoreCalls(shell)).toEqual([{ path: FILE, setAsideExisting: false }]);
  });

  it("is offered in the palette", async () => {
    const shell = seed();
    await renderApp("/projects/p1/list");
    await expect
      .element(page.getByRole("link", { name: "KEEL Keel", exact: true }))
      .toBeInTheDocument();
    await userEvent.keyboard("{Control>}k{/Control}");
    await page.getByRole("option", { name: "Restore from a backup…", exact: true }).click();

    await expect.element(trigger("Garden")).toBeInTheDocument();
    expect(restoreCalls(shell)).toEqual([{ path: FILE, setAsideExisting: false }]);
  });

  it("cannot be dismissed while it runs, and no shortcut opens anything over it", async () => {
    const shell = seed();
    const release = hold(shell, "workspace_restore");
    await renderApp();
    await restoreFromSwitcher();

    const busy = dialog("Restoring the backup");
    await expect.element(busy).toBeInTheDocument();
    await expect.element(busy.getByRole("button", { name: "Cancel", exact: true })).toBeDisabled();
    await expect.element(busy.getByRole("button", { name: "Close", exact: true })).toBeDisabled();
    await expect.element(busy.getByRole("button", { name: /^Restore/ })).toHaveAttribute("data-loading");
    await userEvent.keyboard("{Escape}");
    await userEvent.keyboard("{Control>}k{/Control}");
    await settled();
    await expect.element(busy).toBeInTheDocument();
    await expect.element(dialog("Command palette")).not.toBeInTheDocument();

    release();
    await expect.element(busy).not.toBeInTheDocument();
    await expect.element(trigger("Garden")).toBeInTheDocument();
  });

  it("tells that the backup held no attachments and that the workspace opens read-only", async () => {
    seed({ id: "w5", name: "Garden", attachmentsInBackup: false, readOnly: true });
    await renderApp();
    await restoreFromSwitcher();

    const done = dialog("Restored Garden");
    await expect
      .element(done.getByText("The backup held no attachments, so the restored workspace has none."))
      .toBeInTheDocument();
    await expect
      .element(done.getByText("A newer version of Keel wrote this workspace, so it opens read-only."))
      .toBeInTheDocument();
    await done.getByRole("button", { name: "Done", exact: true }).click();
    await expect.element(done).not.toBeInTheDocument();
    await expect.element(trigger("Garden")).toBeInTheDocument();
  });

  it("says that a restored workspace could not be opened, and keeps the open one", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "workspace_open",
      refuse({ kind: "storage", message: "the workspace is damaged" }),
    );
    await renderApp();
    await restoreFromSwitcher();

    const done = dialog("Restored Garden");
    await expect
      .element(
        done.getByText("It is listed in the workspace switcher, but could not be opened.", {
          exact: true,
        }),
      )
      .toBeInTheDocument();
    await expect
      .element(done.getByText("the workspace is damaged", { exact: true }))
      .toBeInTheDocument();
    expect(shell.state.openWorkspaceId).toBe("w1");
  });
});

describe("restoring over a workspace that is there", () => {
  it("explains that the folder is set aside and asks before it goes on", async () => {
    const shell = seed(OPEN_WORKSPACE);
    await renderApp();
    await restoreFromSwitcher();

    const asked = dialog("My workspace already exists");
    await expect
      .element(
        asked.getByText("Its folder is set aside, not deleted, and the backup takes its place.", {
          exact: true,
        }),
      )
      .toBeInTheDocument();
    await expect.element(asked.getByText(OPEN_FOLDER, { exact: true })).toBeInTheDocument();
    expect(restoreCalls(shell)).toEqual([{ path: FILE, setAsideExisting: false }]);

    await asked.getByRole("button", { name: "Set aside and restore", exact: true }).click();
    const done = dialog("Restored My workspace");
    await expect.element(done.getByText(SET_ASIDE, { exact: true })).toBeInTheDocument();
    expect(restoreCalls(shell)).toEqual([
      { path: FILE, setAsideExisting: false },
      { path: FILE, setAsideExisting: true },
    ]);
    expect(calls(shell, "workspace_open")).toEqual([{ id: "w1" }]);
  });

  it("leaves everything as it was when the question is cancelled", async () => {
    const shell = seed(OPEN_WORKSPACE);
    await renderApp();
    await restoreFromSwitcher();

    const asked = dialog("My workspace already exists");
    await asked.getByRole("button", { name: "Cancel", exact: true }).click();

    await expect.element(asked).not.toBeInTheDocument();
    expect(restoreCalls(shell)).toEqual([{ path: FILE, setAsideExisting: false }]);
    expect(calls(shell, "workspace_open")).toEqual([]);
  });

  it("names the programs to close when another one has the workspace open, and tries again", async () => {
    const shell = seed(OPEN_WORKSPACE);
    shell.state.heldElsewhere.add("w1");
    await renderApp();
    await restoreFromSwitcher();
    await dialog("My workspace already exists")
      .getByRole("button", { name: "Set aside and restore", exact: true })
      .click();

    const inUse = dialog("Another program has the workspace open");
    await expect.element(inUse.getByText(/keel or keel-mcp/)).toBeInTheDocument();
    await expect
      .element(inUse.getByText(`invalid: a process has ${OPEN_FOLDER} open; close it and restore again`))
      .toBeInTheDocument();
    expect(calls(shell, "workspace_open")).toEqual([]);

    shell.state.heldElsewhere.clear();
    await inUse.getByRole("button", { name: "Try again", exact: true }).click();
    await expect.element(dialog("Restored My workspace")).toBeInTheDocument();
    expect(restoreCalls(shell)).toHaveLength(3);
  });
});

describe("a restore that fails", () => {
  it("shows the core's reason and offers another file", async () => {
    const shell = seed();
    shell.state.openPath = "D:\\note.keelbackup";
    await renderApp();
    await restoreFromSwitcher();

    const failed = dialog("The restore reported an error");
    await expect
      .element(
        failed.getByText(
          "invalid: D:\\note.keelbackup is not a backup Keel can use: it is not a zip archive",
          { exact: true },
        ),
      )
      .toBeInTheDocument();
    expect(calls(shell, "workspace_open")).toEqual([]);

    shell.state.openPath = FILE;
    await failed.getByRole("button", { name: "Choose another file…", exact: true }).click();
    await expect.element(trigger("Garden")).toBeInTheDocument();
    await expect.element(failed).not.toBeInTheDocument();
  });

  it("forgets what could be undone when the folder was set aside, since the restored one may be open", async () => {
    const shell = seed(OPEN_WORKSPACE);
    await renderApp();
    await restoreFromSwitcher();
    const asked = dialog("My workspace already exists");
    await expect.element(asked).toBeInTheDocument();
    recordUndoAndRedo();
    expect([undoStack.canUndo, undoStack.canRedo]).toEqual([true, true]);
    const reason = "storage: the workspace is restored here, but not flushed";
    shell.state.failNext.set("workspace_restore", refuse({ kind: "storage", message: reason }));

    await asked.getByRole("button", { name: "Set aside and restore", exact: true }).click();

    await expect
      .element(dialog("The restore reported an error").getByText(reason, { exact: true }))
      .toBeInTheDocument();
    expect([undoStack.canUndo, undoStack.canRedo]).toEqual([false, false]);
  });

  it("keeps what can be undone when nothing was to be set aside", async () => {
    const shell = seed();
    const reason = "storage: the backup cannot be read";
    shell.state.failNext.set("workspace_restore", refuse({ kind: "storage", message: reason }));
    await renderApp();
    await expect.element(trigger()).toBeInTheDocument();
    recordUndoAndRedo();

    await restoreFromSwitcher();

    await expect
      .element(dialog("The restore reported an error").getByText(reason, { exact: true }))
      .toBeInTheDocument();
    expect([undoStack.canUndo, undoStack.canRedo]).toEqual([true, true]);
  });

  it("shows an open dialog that could not be opened", async () => {
    const shell = seed();
    shell.state.failNext.set("plugin:dialog|open", () => {
      throw "dialog.open not allowed";
    });
    await renderApp();
    await restoreFromSwitcher();

    await expect
      .element(dialog("The restore reported an error").getByText("dialog.open not allowed"))
      .toBeInTheDocument();
    expect(restoreCalls(shell)).toEqual([]);
  });
});

describe("restoring from the window of a failed start", () => {
  function seedFailedStart(): Shell {
    const shell = seed();
    shell.state.startupError = { kind: "startup", message: "the workspace is damaged" };
    return shell;
  }

  const offer = () => page.getByRole("button", { name: "Restore from a backup…", exact: true });

  it("restores a backup and opens the app on it", async () => {
    const shell = seedFailedStart();
    await renderApp();
    await offer().click();

    await expect.element(trigger("Garden")).toBeInTheDocument();
    expect(restoreCalls(shell)).toEqual([{ path: FILE, setAsideExisting: false }]);
    expect(calls(shell, "workspace_open")).toEqual([{ id: "w5" }]);
  });

  it("is offered while the workspaces are still being listed", async () => {
    const shell = seedFailedStart();
    const release = hold(shell, "workspaces_list");
    await renderApp();
    await expect
      .element(page.getByRole("status", { name: "Loading workspaces", exact: true }))
      .toBeInTheDocument();
    await offer().click();

    await expect.element(trigger("Garden")).toBeInTheDocument();
    expect(restoreCalls(shell)).toEqual([{ path: FILE, setAsideExisting: false }]);
    release();
  });

  it("is offered when the workspaces cannot be listed", async () => {
    const shell = seedFailedStart();
    shell.state.failNext.set(
      "workspaces_list",
      refuse({ kind: "storage", message: "cannot list the workspaces" }),
    );
    await renderApp();
    await expect.element(text("The workspaces could not be loaded")).toBeInTheDocument();
    await offer().click();

    await expect.element(trigger("Garden")).toBeInTheDocument();
  });
});
