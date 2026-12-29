// The toasts and the palette are sized by the stylesheet; without it an inert backdrop can cover
// the page. With it the sidebar is hidden below the `md` breakpoint, so the tests run in a viewport
// above it.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node, refuse } from "@/test/mock-core";
import { expectNeverShown, expectToastClosed } from "@/test/toast-absence";
import { backupFileName, formatSize, resetBackup } from "./backup";

type Shell = ReturnType<typeof installMockCore>;

const FILE = "D:\\Backups\\home.keelbackup";

function seed(options: { readOnly?: boolean } = {}): Shell {
  const shell = installMockCore(options);
  shell.state.projects.push(node("p1", "project", "KEEL", "Keel"));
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

// While it is busy the button is also named by its spinner.
const button = () => page.getByRole("button", { name: /^Back up now…/ });
const text = (content: string) => page.getByText(content, { exact: true });

beforeEach(async () => {
  await page.viewport(1024, 768);
  installMatchMedia(false);
  window.localStorage.clear();
  resetBackup();
});

afterEach(async () => {
  await cleanup();
  clearMocks();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  window.localStorage.clear();
});

describe("Back up now in Settings", () => {
  it("asks where to with the workspace's name and the day, backs up there and names the file and its size", async () => {
    const shell = seed();
    await renderApp("/settings");
    await button().click();

    await expect.element(text("Workspace backed up")).toBeInTheDocument();
    await expect.element(text("1.2 MB · home.keelbackup")).toBeInTheDocument();
    expect(calls(shell, "workspace_backup")).toEqual([{ workspace: "w1", path: FILE }]);
    expect(calls(shell, "plugin:dialog|save")).toEqual([
      {
        options: {
          title: "Back up the workspace",
          defaultPath: backupFileName("My workspace", new Date()),
          filters: [{ name: "Keel backup", extensions: ["keelbackup"] }],
        },
      },
    ]);
    await expect.element(text("Backing up the workspace…")).not.toBeInTheDocument();
    await expect.element(button()).toBeEnabled();
  });

  it("is busy while the backup runs, and the palette starts no second one", async () => {
    const shell = seed();
    const release = hold(shell, "workspace_backup");
    await renderApp("/settings");
    await button().click();

    await expect.element(text("Backing up the workspace…")).toBeInTheDocument();
    await expect.element(button()).toBeDisabled();
    await userEvent.keyboard("{Control>}k{/Control}");
    await page.getByRole("option", { name: "Back up workspace…", exact: true }).click();
    // Toasts are dialogs too, so the palette is named.
    await expect
      .element(page.getByRole("dialog", { name: "Command palette", exact: true }))
      .not.toBeInTheDocument();
    expect(calls(shell, "plugin:dialog|save")).toHaveLength(1);

    release();
    await expect.element(text("Workspace backed up")).toBeInTheDocument();
    await expect.element(text("Backing up the workspace…")).not.toBeInTheDocument();
    await expect.element(button()).toBeEnabled();
    expect(calls(shell, "workspace_backup")).toHaveLength(1);
  });

  it("does nothing when the save dialog is closed without a file", async () => {
    const shell = seed();
    shell.state.savePath = null;
    await renderApp("/settings");
    await button().click();

    await expect.poll(() => calls(shell, "plugin:dialog|save")).toHaveLength(1);
    await expect.element(button()).toBeEnabled();
    expect(calls(shell, "workspace_backup")).toEqual([]);
    await expect.element(text("Workspace backed up")).not.toBeInTheDocument();
    await expect.element(text("The backup failed")).not.toBeInTheDocument();
  });

  it("shows the reason of a failed backup in a toast and under the row, until the next one starts", async () => {
    const shell = seed();
    const reason = "invalid: the destination is inside the workspace folder";
    shell.state.failNext.set("workspace_backup", refuse({ kind: "validation", message: reason }));
    await renderApp("/settings");
    await button().click();

    const inRow = page.getByRole("alert").filter({ hasText: `The backup failed. ${reason}` });
    await expect.element(inRow).toBeInTheDocument();
    await expect.element(text("The backup failed")).toBeInTheDocument();
    await expect.element(text(reason)).toBeInTheDocument();
    await expect.element(text("Workspace backed up")).not.toBeInTheDocument();
    await expect.element(text("Backing up the workspace…")).not.toBeInTheDocument();

    await button().click();
    await expect.element(text("Workspace backed up")).toBeInTheDocument();
    await expect.element(inRow).not.toBeInTheDocument();
  });

  it("shows a save dialog that could not be opened as a failed backup", async () => {
    const shell = seed();
    shell.state.failNext.set("plugin:dialog|save", () => {
      throw "dialog.save not allowed";
    });
    await renderApp("/settings");
    await button().click();

    await expect.element(text("The backup failed")).toBeInTheDocument();
    await expect.element(button()).toBeEnabled();
    expect(calls(shell, "workspace_backup")).toEqual([]);
  });

  it("backs up the workspace it was asked for, and shows no failure when the app left it meanwhile", async () => {
    const shell = seed();
    shell.state.workspaces.push({
      id: "w2",
      dir: "C:\\data\\workspaces\\w2",
      name: "Second",
      read_only: false,
      problem: null,
    });
    const choose = hold(shell, "plugin:dialog|save");
    await renderApp("/settings");
    await button().click();
    await expect.poll(() => calls(shell, "plugin:dialog|save")).toHaveLength(1);

    // A switch finishes while the save dialog is open.
    await page.getByRole("button", { name: "My workspace", exact: true }).click();
    await page.getByRole("menuitem", { name: "Second", exact: true }).click();
    await expect
      .element(page.getByRole("button", { name: "Second", exact: true }))
      .toBeInTheDocument();
    await page.getByRole("link", { name: "Settings", exact: true }).click();
    await expect.element(button()).toBeDisabled();
    choose();

    // The button is free again once the refusal has been handled.
    await expect.element(button()).toBeEnabled();
    expect(calls(shell, "workspace_backup")).toEqual([{ workspace: "w1", path: FILE }]);
    await expectNeverShown("The backup failed");
    await expectToastClosed(text("Backing up the workspace…"));
    await expect.element(text("Workspace backed up")).not.toBeInTheDocument();

    // The workspace that was left has no failure to show either.
    await page.getByRole("button", { name: "Second", exact: true }).click();
    await page.getByRole("menuitem", { name: "My workspace", exact: true }).click();
    await page.getByRole("link", { name: "Settings", exact: true }).click();
    await expect.element(button()).toBeEnabled();
    await expectNeverShown("The backup failed");
  });

  it("works in a read-only workspace and says when the backup restores read-only", async () => {
    const shell = seed({ readOnly: true });
    shell.state.backupReport = { restores_read_only: true };
    await renderApp("/settings");
    await expect.element(button()).toBeEnabled();
    await button().click();

    await expect.element(text("Workspace backed up")).toBeInTheDocument();
    await expect.element(text("This backup restores read-only")).toBeInTheDocument();
    expect(calls(shell, "workspace_backup")).toEqual([{ workspace: "w1", path: FILE }]);
  });

  it("warns about what a backup may lack and about damaged attachments", async () => {
    const shell = seed();
    shell.state.backupReport = { unread_changes: 1, mismatched_attachments: 2 };
    await renderApp("/settings");
    await button().click();

    await expect.element(text("Workspace backed up")).toBeInTheDocument();
    await expect.element(text("The backup may lack some changes")).toBeInTheDocument();
    await expect.element(text("A damaged attachment is in the backup")).toBeInTheDocument();
    await expect
      .element(text("2 files do not have the content their names say."))
      .toBeInTheDocument();
  });
});

describe("Back up workspace in the palette", () => {
  it("backs the open workspace up from a page that is not Settings", async () => {
    const shell = seed();
    await renderApp("/projects/p1/list");
    await expect
      .element(page.getByRole("link", { name: "KEEL Keel", exact: true }))
      .toBeInTheDocument();
    await userEvent.keyboard("{Control>}k{/Control}");
    await page.getByRole("option", { name: "Back up workspace…", exact: true }).click();

    await expect.element(text("Workspace backed up")).toBeInTheDocument();
    expect(calls(shell, "workspace_backup")).toEqual([{ workspace: "w1", path: FILE }]);
  });
});

describe("what a backup is called and how large it is said to be", () => {
  it("takes out of the workspace's name what a Windows file name cannot hold", () => {
    const on = new Date(2026, 0, 5);
    expect(backupFileName('Home: plans / "2026"?', on)).toBe(
      "Home- plans - -2026-- 2026-01-05.keelbackup",
    );
    expect(backupFileName("   ", on)).toBe("Keel workspace 2026-01-05.keelbackup");
    expect(backupFileName("a".repeat(200), on)).toBe(`${"a".repeat(80)} 2026-01-05.keelbackup`);
  });

  it("gives a size in the largest unit that keeps it under a thousand", () => {
    expect(formatSize(999)).toBe("999 bytes");
    expect(formatSize(1000)).toBe("1.0 KB");
    expect(formatSize(999_999)).toBe("1.0 MB");
    expect(formatSize(5_300_000_000)).toBe("5.3 GB");
  });
});
