// The toasts, the menu and the palette are sized by the stylesheet; without it an inert backdrop can
// cover the page. With it the sidebar is hidden below the `md` breakpoint, so the tests run in a
// viewport above it.
import { QueryClient } from "@tanstack/react-query";
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { datedFileName } from "@/features/workspaces/backup";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node, refuse, workspaceInfo } from "@/test/mock-core";
import { expectNeverShown, expectToastClosed } from "@/test/toast-absence";
import { WORKSPACE_INFO_KEY } from "@/lib/use-core";
import { exportToFile, resetExports, WORKSPACE_EXPORT } from "./export";

type Shell = ReturnType<typeof installMockCore>;

const CSV = "D:\\Exports\\keel.csv";
const JSON_FILE = "D:\\Exports\\everything.json";

function seed(options: { readOnly?: boolean } = {}): Shell {
  const shell = installMockCore(options);
  shell.state.projects.push(
    node("p1", "project", "KEEL", "Keel"),
    node("p2", "project", "WEB", "Website"),
  );
  shell.state.savePath = JSON_FILE;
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

// While it is busy a button or a row is also named by its spinner.
const settingsButton = () => page.getByRole("button", { name: /Export workspace as JSON…/ });
const menuItem = (name: string) => page.getByRole("menuitem", { name: new RegExp(`${name}$`) });
const option = (name: string) => page.getByRole("option", { name: new RegExp(`${name}$`) });
const text = (content: string) => page.getByText(content, { exact: true });
const projectLink = (name: string) => page.getByRole("link", { name, exact: true });

async function openMenu(link: string) {
  await expect.element(projectLink(link)).toBeInTheDocument();
  await projectLink(link).click({ button: "right" });
}

async function openPalette() {
  await userEvent.keyboard("{Control>}k{/Control}");
  await expect
    .element(page.getByRole("combobox", { name: "Search items or run a command" }))
    .toHaveFocus();
}

beforeEach(async () => {
  await page.viewport(1024, 768);
  installMatchMedia(false);
  window.localStorage.clear();
  resetExports();
});

afterEach(async () => {
  await cleanup();
  clearMocks();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  window.localStorage.clear();
});

describe("Export workspace as JSON in Settings", () => {
  it("asks where to with the workspace's name and the day, exports there and shows the file in its folder", async () => {
    const shell = seed();
    await renderApp("/settings");
    await settingsButton().click();

    await expect.element(text("Workspace exported")).toBeInTheDocument();
    await expect.element(text("everything.json")).toBeInTheDocument();
    expect(calls(shell, "export_json")).toEqual([
      { workspace: "w1", path: JSON_FILE, project: null },
    ]);
    expect(calls(shell, "plugin:dialog|save")).toEqual([
      {
        options: {
          title: "Export the workspace as JSON",
          defaultPath: datedFileName("My workspace", "", new Date(), "json"),
          filters: [{ name: "JSON", extensions: ["json"] }],
        },
      },
    ]);
    await expect.element(text("Exporting the workspace…")).not.toBeInTheDocument();
    await expect.element(settingsButton()).toBeEnabled();

    await page.getByRole("button", { name: "Show in folder", exact: true }).click();
    await expect
      .poll(() => calls(shell, "plugin:opener|reveal_item_in_dir"))
      .toEqual([{ paths: [JSON_FILE] }]);
  });

  it("says so when the folder cannot be shown", async () => {
    const shell = seed();
    shell.state.failNext.set("plugin:opener|reveal_item_in_dir", () => {
      throw "the file is gone";
    });
    await renderApp("/settings");
    await settingsButton().click();
    await page.getByRole("button", { name: "Show in folder", exact: true }).click();

    await expect.element(text("The folder could not be opened")).toBeInTheDocument();
    await expect.element(text("the file is gone")).toBeInTheDocument();
  });

  it("stays busy across pages, and starts no second export of the workspace meanwhile", async () => {
    const shell = seed();
    const release = hold(shell, "export_json");
    await renderApp("/settings");
    await settingsButton().click();

    await expect.element(text("Exporting the workspace…")).toBeInTheDocument();
    await expect.element(settingsButton()).toBeDisabled();

    // The busy state is not the page's: it is there on another one.
    await projectLink("KEEL Keel").click();
    await expect.element(settingsButton()).not.toBeInTheDocument();
    await expect.element(text("Exporting the workspace…")).toBeInTheDocument();
    await openPalette();
    await expect
      .element(option("Export workspace as JSON…"))
      .toHaveAttribute("aria-disabled", "true");
    await userEvent.keyboard("{Escape}");

    await projectLink("Settings").click();
    await expect.element(settingsButton()).toBeDisabled();
    expect(calls(shell, "plugin:dialog|save")).toHaveLength(1);

    release();
    await expect.element(text("Workspace exported")).toBeInTheDocument();
    await expect.element(text("Exporting the workspace…")).not.toBeInTheDocument();
    await expect.element(settingsButton()).toBeEnabled();
    expect(calls(shell, "export_json")).toHaveLength(1);
  });

  it("does nothing when the save dialog is closed without a file", async () => {
    const shell = seed();
    shell.state.savePath = null;
    await renderApp("/settings");
    await settingsButton().click();

    await expect.poll(() => calls(shell, "plugin:dialog|save")).toHaveLength(1);
    await expect.element(settingsButton()).toBeEnabled();
    expect(calls(shell, "export_json")).toEqual([]);
    await expect.element(text("Workspace exported")).not.toBeInTheDocument();
    await expect.element(text("The export failed")).not.toBeInTheDocument();
  });

  it("shows the reason of a failed export in a toast and under the row, until the next one starts", async () => {
    const shell = seed();
    const reason = "cannot write D:\\Exports\\everything.json: access is denied";
    shell.state.failNext.set("export_json", refuse({ kind: "storage", message: reason }));
    await renderApp("/settings");
    await settingsButton().click();

    const inRow = page.getByRole("alert").filter({ hasText: `The export failed. ${reason}` });
    await expect.element(inRow).toBeInTheDocument();
    await expect.element(text("The export failed")).toBeInTheDocument();
    await expect.element(text(reason)).toBeInTheDocument();
    await expect.element(text("Workspace exported")).not.toBeInTheDocument();
    await expect.element(text("Exporting the workspace…")).not.toBeInTheDocument();
    await expect.element(settingsButton()).toBeEnabled();

    await settingsButton().click();
    await expect.element(text("Workspace exported")).toBeInTheDocument();
    await expect.element(inRow).not.toBeInTheDocument();
  });

  it("shows a save dialog that could not be opened as a failed export", async () => {
    const shell = seed();
    shell.state.failNext.set("plugin:dialog|save", () => {
      throw "dialog.save not allowed";
    });
    await renderApp("/settings");
    await settingsButton().click();

    await expect.element(text("The export failed")).toBeInTheDocument();
    await expect.element(settingsButton()).toBeEnabled();
    expect(calls(shell, "export_json")).toEqual([]);
  });

  it("shows why a file in the workspace folder is refused", async () => {
    const shell = seed();
    const path = "C:\\data\\workspaces\\w1\\all.json";
    shell.state.savePath = path;
    await renderApp("/settings");
    await settingsButton().click();

    const reason = `invalid: an export cannot be written into the workspace folder: ${path}`;
    await expect
      .element(page.getByRole("alert").filter({ hasText: `The export failed. ${reason}` }))
      .toBeInTheDocument();
    await expect.element(text(reason)).toBeInTheDocument();
    await expect.element(text("Workspace exported")).not.toBeInTheDocument();
    expect(calls(shell, "export_json")).toEqual([{ workspace: "w1", path, project: null }]);
  });

  it("exports the workspace it was asked for, and shows no failure when the app left it meanwhile", async () => {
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
    await settingsButton().click();
    await expect.poll(() => calls(shell, "plugin:dialog|save")).toHaveLength(1);

    // A switch finishes while the save dialog is open.
    await page.getByRole("button", { name: "My workspace", exact: true }).click();
    await page.getByRole("menuitem", { name: "Second", exact: true }).click();
    await expect
      .element(page.getByRole("button", { name: "Second", exact: true }))
      .toBeInTheDocument();
    choose();

    await expect.poll(() => calls(shell, "export_json")).toHaveLength(1);
    expect(calls(shell, "export_json")).toEqual([
      { workspace: "w1", path: JSON_FILE, project: null },
    ]);
    await expectNeverShown("The export failed");
    await expectToastClosed(text("Exporting the workspace…"));
    await expect.element(text("Workspace exported")).not.toBeInTheDocument();

    // Back in the workspace that was left, its export is over and has left no failure.
    await page.getByRole("button", { name: "Second", exact: true }).click();
    await page.getByRole("menuitem", { name: "My workspace", exact: true }).click();
    await projectLink("Settings").click();
    await expect.element(settingsButton()).toBeEnabled();
    await expectNeverShown("The export failed");
  });

  it("works in a read-only workspace", async () => {
    const shell = seed({ readOnly: true });
    await renderApp("/settings");
    await expect.element(settingsButton()).toBeEnabled();
    await settingsButton().click();

    await expect.element(text("Workspace exported")).toBeInTheDocument();
    expect(calls(shell, "export_json")).toEqual([
      { workspace: "w1", path: JSON_FILE, project: null },
    ]);
  });
});

describe("two starts of one export before anything is drawn", () => {
  it("open one save dialog and export once", async () => {
    const shell = seed();
    const client = new QueryClient();
    client.setQueryData(WORKSPACE_INFO_KEY, workspaceInfo(false));

    await Promise.all([
      exportToFile(client, WORKSPACE_EXPORT),
      exportToFile(client, WORKSPACE_EXPORT),
    ]);

    expect(calls(shell, "plugin:dialog|save")).toHaveLength(1);
    expect(calls(shell, "export_json")).toHaveLength(1);
  });
});

describe("the exports in a project's menu", () => {
  it("exports the project of the menu as CSV, with its name and the day proposed", async () => {
    const shell = seed();
    shell.state.savePath = CSV;
    await renderApp();
    await openMenu("WEB Website");
    await menuItem("Export as CSV…").click();

    await expect.element(text("Project exported")).toBeInTheDocument();
    await expect.element(text("keel.csv")).toBeInTheDocument();
    expect(calls(shell, "export_csv")).toEqual([{ workspace: "w1", path: CSV, project: "p2" }]);
    expect(calls(shell, "export_json")).toEqual([]);
    expect(calls(shell, "plugin:dialog|save")).toEqual([
      {
        options: {
          title: "Export the project as CSV",
          defaultPath: datedFileName("Website", "", new Date(), "csv"),
          filters: [{ name: "CSV", extensions: ["csv"] }],
        },
      },
    ]);
  });

  it("exports the project as JSON from the actions button", async () => {
    const shell = seed();
    await renderApp();
    await page.getByRole("button", { name: "Actions for Keel", exact: true }).click();
    await menuItem("Export as JSON…").click();

    await expect.element(text("Project exported")).toBeInTheDocument();
    expect(calls(shell, "export_json")).toEqual([
      { workspace: "w1", path: JSON_FILE, project: "p1" },
    ]);
  });

  it("is busy for the export that runs alone, while the other exports can still start", async () => {
    const shell = seed();
    shell.state.savePath = CSV;
    const release = hold(shell, "export_csv");
    await renderApp();
    await openMenu("KEEL Keel");
    await menuItem("Export as CSV…").click();
    await expect.element(text("Exporting the project…")).toBeInTheDocument();

    await openMenu("KEEL Keel");
    await expect.element(menuItem("Export as CSV…")).toHaveAttribute("aria-disabled", "true");
    await expect.element(menuItem("Export as JSON…")).not.toHaveAttribute("aria-disabled");
    await userEvent.keyboard("{Escape}");
    await openMenu("WEB Website");
    await expect.element(menuItem("Export as CSV…")).not.toHaveAttribute("aria-disabled");
    await menuItem("Export as JSON…").click();
    await expect.element(text("Project exported")).toBeInTheDocument();
    expect(calls(shell, "export_json")).toEqual([{ workspace: "w1", path: CSV, project: "p2" }]);

    release();
    await expect.element(text("Exporting the project…")).not.toBeInTheDocument();
    await openMenu("KEEL Keel");
    await expect.element(menuItem("Export as CSV…")).not.toHaveAttribute("aria-disabled");
    expect(calls(shell, "export_csv")).toEqual([{ workspace: "w1", path: CSV, project: "p1" }]);
  });

  it("shows the core's reason when the export is refused", async () => {
    const shell = seed();
    const reason = "invalid: project p1 is deleted";
    shell.state.failNext.set("export_csv", refuse({ kind: "validation", message: reason }));
    await renderApp();
    await openMenu("KEEL Keel");
    await menuItem("Export as CSV…").click();

    await expect.element(text("The export failed")).toBeInTheDocument();
    await expect.element(text(reason)).toBeInTheDocument();
    await expect.element(text("Project exported")).not.toBeInTheDocument();
  });

  it("offers both exports in a read-only workspace", async () => {
    const shell = seed({ readOnly: true });
    await renderApp();
    await openMenu("KEEL Keel");
    await expect.element(menuItem("Rename…")).toHaveAttribute("aria-disabled", "true");
    await expect.element(menuItem("Export as JSON…")).not.toHaveAttribute("aria-disabled");
    await menuItem("Export as CSV…").click();

    await expect.element(text("Project exported")).toBeInTheDocument();
    expect(calls(shell, "export_csv")).toEqual([
      { workspace: "w1", path: JSON_FILE, project: "p1" },
    ]);
  });
});

describe("the exports in the command palette", () => {
  it("exports the workspace from any page, and offers no project's export outside a project", async () => {
    const shell = seed();
    await renderApp("/trash");
    await expect.element(projectLink("KEEL Keel")).toBeInTheDocument();
    await openPalette();
    await userEvent.keyboard("export");
    await expect.element(option("Export workspace as JSON…")).toBeInTheDocument();
    await expect.element(option("Export Keel as CSV…")).not.toBeInTheDocument();
    await option("Export workspace as JSON…").click();

    await expect.element(text("Workspace exported")).toBeInTheDocument();
    expect(calls(shell, "export_json")).toEqual([
      { workspace: "w1", path: JSON_FILE, project: null },
    ]);
  });

  it("exports the open project, and no other", async () => {
    const shell = seed({ readOnly: true });
    await renderApp("/projects/p2/list");
    await expect.element(projectLink("WEB Website")).toBeInTheDocument();
    await openPalette();
    await userEvent.keyboard("export");
    await expect.element(option("Export Website as JSON…")).toBeInTheDocument();
    await expect.element(option("Export Keel as JSON…")).not.toBeInTheDocument();
    await option("Export Website as CSV…").click();

    await expect.element(text("Project exported")).toBeInTheDocument();
    expect(calls(shell, "export_csv")).toEqual([
      { workspace: "w1", path: JSON_FILE, project: "p2" },
    ]);

    await openPalette();
    await userEvent.keyboard("export");
    await option("Export Website as JSON…").click();
    await expect.poll(() => calls(shell, "export_json")).toEqual([
      { workspace: "w1", path: JSON_FILE, project: "p2" },
    ]);
  });
});
