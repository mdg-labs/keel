// The menu, the dialogs and their backdrops are sized by the stylesheet; without it an inert
// backdrop can cover the page and a popup can sit outside the test viewport. With it the sidebar
// is hidden below the `md` breakpoint, so the tests run in a viewport above it.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { readLastOpen, storeLastOpen } from "@/features/shell/device-state";
import { renderApp } from "@/features/shell/render-app";
import type { WorkspaceSummary_Serialize } from "@/lib/bindings.gen";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node, refuse } from "@/test/mock-core";

type Shell = ReturnType<typeof installMockCore>;

function summary(
  id: string | null,
  name: string | null,
  extra: Partial<WorkspaceSummary_Serialize> = {},
): WorkspaceSummary_Serialize {
  return {
    id,
    dir: `C:\\data\\workspaces\\${id ?? "folder"}`,
    name,
    read_only: false,
    problem: null,
    ...extra,
  };
}

/** A shell with the open workspace `w1` and, when asked, the others the switcher lists. */
function seed(others: WorkspaceSummary_Serialize[] = [], options: { readOnly?: boolean } = {}): Shell {
  const shell = installMockCore(options);
  shell.state.workspaces.push(...others);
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

const trigger = (name = "My workspace") => page.getByRole("button", { name, exact: true });

async function openMenu(name = "My workspace") {
  await expect.element(trigger(name)).toBeInTheDocument();
  await trigger(name).click();
  await expect.element(page.getByRole("menu")).toBeInTheDocument();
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

describe("the workspaces the menu lists", () => {
  it("lists the other workspaces, badges a read-only one and disables one that cannot be read, with the problem", async () => {
    const shell = seed([
      summary("w2", "Second"),
      summary("w3", "Newer", { read_only: true }),
      summary(null, null, { problem: "the folder is a link; links are not followed" }),
      summary("w5", null, { problem: "the document does not load" }),
    ]);
    await renderApp();
    await openMenu();

    const second = page.getByRole("menuitem", { name: "Second", exact: true });
    await expect.element(second).toBeInTheDocument();
    await expect.element(second).not.toHaveAttribute("aria-disabled", "true");
    const newer = page.getByRole("menuitem", { name: "Newer Read-only", exact: true });
    await expect.element(newer).toBeInTheDocument();
    await expect.element(newer.getByText("Read-only", { exact: true })).toBeInTheDocument();

    // A workspace that cannot be read is named by its folder, shows why and cannot be chosen.
    const linked = page.getByRole("menuitem", {
      name: "folder the folder is a link; links are not followed",
      exact: true,
    });
    await expect.element(linked).toHaveAttribute("aria-disabled", "true");
    const damaged = page.getByRole("menuitem", {
      name: "w5 the document does not load",
      exact: true,
    });
    await expect.element(damaged).toHaveAttribute("aria-disabled", "true");

    // The open workspace is the trigger, not a row.
    await expect
      .element(page.getByRole("menuitem", { name: "My workspace", exact: true }))
      .not.toBeInTheDocument();
    await linked.click({ force: true });
    await damaged.click({ force: true });
    expect(shell.callsOf("workspace_open")).toEqual([]);
  });

  it("says why a workspace is read from an older snapshot, and opens it", async () => {
    const shell = seed([
      summary("w2", null, { read_only: true, damaged_snapshot: "the newest snapshot is damaged" }),
    ]);
    await renderApp();
    await openMenu();

    const behind = page.getByRole("menuitem", {
      name: "w2 Read-only the newest snapshot is damaged",
      exact: true,
    });
    await expect.element(behind).not.toHaveAttribute("aria-disabled", "true");
    await behind.click();
    await vi.waitFor(() =>
      expect(shell.callsOf("workspace_open").map((call) => call.payload)).toEqual([{ id: "w2" }]),
    );
  });

  it("shows a loading state while the list is read", async () => {
    const shell = seed([summary("w2", "Second")]);
    const release = hold(shell, "workspaces_list");
    await renderApp();
    await openMenu();
    await expect
      .element(page.getByRole("status", { name: "Loading workspaces", exact: true }))
      .toBeInTheDocument();
    const loading = page.getByRole("status", { name: "Loading workspaces", exact: true }).element();
    expect(loading.querySelectorAll("[data-slot=skeleton]").length).toBeGreaterThan(0);
    expect(page.getByRole("menu").element().querySelectorAll(".animate-spin")).toHaveLength(0);
    await expect
      .element(page.getByRole("menuitem", { name: "Second", exact: true }))
      .not.toBeInTheDocument();
    expect(page.getByText("No other workspaces").elements()).toEqual([]);
    release();
    await expect
      .element(page.getByRole("menuitem", { name: "Second", exact: true }))
      .toBeInTheDocument();
    await expect
      .element(page.getByRole("status", { name: "Loading workspaces", exact: true }))
      .not.toBeInTheDocument();
  });

  it("draws the skeleton rows of the list only after 200 ms", async () => {
    const shell = seed([summary("w2", "Second")]);
    hold(shell, "workspaces_list");
    await renderApp();
    await trigger().click();
    await expect.element(page.getByRole("menu")).toBeInTheDocument();
    expect(page.getByRole("menu").element().querySelectorAll("[data-slot=skeleton]")).toHaveLength(0);
    expect(page.getByRole("menu").element().querySelectorAll("[role=status]")).toHaveLength(0);
    await expect
      .element(page.getByRole("status", { name: "Loading workspaces", exact: true }))
      .toBeInTheDocument();
  });

  it("offers only its own actions when the data folder holds just the open workspace", async () => {
    seed();
    await renderApp();
    await openMenu();
    await expect.element(page.getByText("No other workspaces", { exact: true })).toBeInTheDocument();
    const names = page
      .getByRole("menuitem")
      .elements()
      .map((item) => item.textContent);
    expect(names).toEqual(["New workspace…", "Rename workspace…", "Restore from a backup…"]);
  });

  it("shows a failed list as an error with a retry, and the open workspace is still shown", async () => {
    const shell = seed([summary("w2", "Second")]);
    shell.state.failNext.set(
      "workspaces_list",
      refuse({ kind: "storage", message: "cannot list the workspaces: access denied" }),
    );
    await renderApp();
    await openMenu();

    const alert = page.getByRole("alert");
    await expect
      .element(alert.getByText("The workspaces could not be loaded", { exact: true }))
      .toBeInTheDocument();
    await expect
      .element(alert.getByText("cannot list the workspaces: access denied", { exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByText("No other workspaces")).not.toBeInTheDocument();
    await expect.element(trigger()).toBeInTheDocument();

    await alert.getByRole("button", { name: "Try again", exact: true }).click();
    await expect
      .element(page.getByRole("menuitem", { name: "Second", exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
  });
});

describe("switching", () => {
  it("opens the chosen workspace, starts every core query over and goes to the start page", async () => {
    const shell = seed([summary("w2", "Second")]);
    const { router, client } = await renderApp("/projects/p1/list");
    await expect
      .element(page.getByRole("link", { name: "KEEL Keel", exact: true }))
      .toBeInTheDocument();
    storeLastOpen({ projectId: "p1", view: "list" });
    const before = shell.callsOf("core_query:list_projects").length;

    // The other workspace has other projects; the cache holds the answer of the first.
    shell.state.projects.splice(0, 1, node("p9", "project", "OTHER", "Other"));
    await openMenu();
    await page.getByRole("menuitem", { name: "Second", exact: true }).click();

    await expect.element(trigger("Second")).toBeInTheDocument();
    await expect
      .element(page.getByRole("link", { name: "OTHER Other", exact: true }))
      .toBeInTheDocument();
    await expect
      .element(page.getByRole("link", { name: "KEEL Keel", exact: true }))
      .not.toBeInTheDocument();
    expect(shell.callsOf("core_query:list_projects").length).toBeGreaterThan(before);
    expect(shell.callsOf("workspace_open").map((call) => call.payload)).toEqual([{ id: "w2" }]);
    expect(router.state.location.pathname).toBe("/");
    // The project that was open last belonged to the workspace that was left.
    expect(readLastOpen()).toBeNull();
    // `workspace-info` describes the workspace that is open now, and the menu closed.
    expect(client.getQueryData(["workspace-info"])).toMatchObject({ workspace: { id: "w2" } });
    await expect.element(page.getByRole("menu")).not.toBeInTheDocument();

    // The list is read again: the first workspace is among the others now.
    await openMenu("Second");
    await expect
      .element(page.getByRole("menuitem", { name: "My workspace", exact: true }))
      .toBeInTheDocument();
  });

  it("shows the spinner of a switch in the row that was chosen, and only there", async () => {
    const shell = seed([summary("w2", "Second"), summary("w3", "Third")]);
    const release = hold(shell, "workspace_open");
    await renderApp();
    await openMenu();
    await page.getByRole("menuitem", { name: "Second", exact: true }).click();

    const status = page.getByRole("status", { name: "Opening the workspace", exact: true });
    await expect.element(status).toBeInTheDocument();
    const menu = page.getByRole("menu").element();
    expect(menu.querySelectorAll("[role=status]")).toHaveLength(1);
    expect(status.element().closest("[role=menuitem]")?.textContent).toContain("Second");
    expect(status.element().closest("[role=menuitem]")?.getAttribute("aria-disabled")).toBe("true");
    release();
    await expect.element(trigger("Second")).toBeInTheDocument();
  });

  it("shows a failed switch as an error in the menu while the open workspace stays shown", async () => {
    const shell = seed([summary("w2", "Second")]);
    const { router } = await renderApp("/projects/p1/list");
    await expect
      .element(page.getByRole("link", { name: "KEEL Keel", exact: true }))
      .toBeInTheDocument();
    shell.state.failNext.set(
      "workspace_open",
      refuse({ kind: "storage", message: "the workspace is damaged" }),
    );
    await openMenu();
    await page.getByRole("menuitem", { name: "Second", exact: true }).click();

    const alert = page.getByRole("alert");
    await expect
      .element(alert.getByText("The workspace could not be opened", { exact: true }))
      .toBeInTheDocument();
    await expect
      .element(alert.getByText("the workspace is damaged", { exact: true }))
      .toBeInTheDocument();
    // Nothing moved: the same workspace, route and projects.
    await expect.element(trigger()).toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/projects/p1/list");
    expect(shell.state.openWorkspaceId).toBe("w1");
    await expect
      .element(page.getByRole("link", { name: "KEEL Keel", exact: true }))
      .toBeInTheDocument();

    // The menu is still there and the next try works.
    await page.getByRole("menuitem", { name: "Second", exact: true }).click();
    await expect.element(trigger("Second")).toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/");
  });

  it("does not show an error for a call on the workspace that was left that is answered as closed after the switch", async () => {
    const shell = seed([summary("w2", "Second")]);
    // The sidebar's request for the projects is on its way when the switch happens, and the
    // workspace it asked is closed when it is answered.
    const release = hold(shell, "core_query:list_projects");
    shell.state.failNext.set(
      "core_query:list_projects",
      refuse({
        kind: "workspace_closed",
        message: "the workspace was closed after a failed write",
        outcome_unknown: false,
      }),
    );
    const { client } = await renderApp();
    await expect.element(trigger()).toBeInTheDocument();
    await openMenu();
    await page.getByRole("menuitem", { name: "Second", exact: true }).click();
    await expect.element(trigger("Second")).toBeInTheDocument();

    release();
    await expect
      .poll(() => shell.callsOf("core_query:list_projects").length)
      .toBeGreaterThanOrEqual(2);
    await expect
      .element(page.getByRole("link", { name: "KEEL Keel", exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
    await expect.element(trigger("Second")).toBeInTheDocument();
    expect(client.getQueryData(["workspace-info"])).toMatchObject({ workspace: { id: "w2" } });
    // Only the load before the switch asked for the info.
    expect(shell.callsOf("workspace_info").map((call) => call.payload)).toEqual([{ retry: false }]);
  });
});

describe("creating a workspace", () => {
  async function openDialog() {
    await openMenu();
    await page.getByRole("menuitem", { name: "New workspace…", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "New workspace", exact: true });
    await expect.element(dialog).toBeInTheDocument();
    return dialog;
  }

  it("creates the workspace, opens it and goes to the start page", async () => {
    const shell = seed();
    const { router } = await renderApp("/projects/p1/list");
    const dialog = await openDialog();
    await dialog.getByRole("textbox", { name: "Name", exact: true }).fill("  Third  ");
    await dialog.getByRole("button", { name: "Create workspace", exact: true }).click();

    await expect.element(trigger("Third")).toBeInTheDocument();
    expect(shell.callsOf("workspace_create").map((call) => call.payload)).toEqual([
      { name: "Third" },
    ]);
    expect(shell.callsOf("workspace_open").map((call) => call.payload)).toEqual([{ id: "w2" }]);
    expect(router.state.location.pathname).toBe("/");
    await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
  });

  it("asks for a name and shows what the core refuses, with the dialog still open", async () => {
    const shell = seed();
    await renderApp();
    const dialog = await openDialog();
    await dialog.getByRole("button", { name: "Create workspace", exact: true }).click();
    await expect.element(dialog.getByText("Enter a name.", { exact: true })).toBeInTheDocument();
    expect(shell.callsOf("workspace_create")).toEqual([]);

    shell.state.failNext.set(
      "workspace_create",
      refuse({ kind: "validation", message: "the name is too long" }),
    );
    await dialog.getByRole("textbox", { name: "Name", exact: true }).fill("Third");
    await dialog.getByRole("button", { name: "Create workspace", exact: true }).click();
    await expect
      .element(dialog.getByRole("alert").getByText("the name is too long", { exact: true }))
      .toBeInTheDocument();
    expect(shell.callsOf("workspace_open")).toEqual([]);
  });

  it("clears the missing-name message and the refusal once the name is edited", async () => {
    const shell = seed();
    await renderApp();
    const dialog = await openDialog();
    const name = dialog.getByRole("textbox", { name: "Name", exact: true });
    await dialog.getByRole("button", { name: "Create workspace", exact: true }).click();
    await expect.element(dialog.getByText("Enter a name.", { exact: true })).toBeInTheDocument();
    await expect.element(name).toHaveAttribute("aria-invalid", "true");

    await name.fill("Third");
    await expect.element(dialog.getByText("Enter a name.", { exact: true })).not.toBeInTheDocument();
    expect(name.element().getAttribute("aria-invalid")).toBe("false");

    shell.state.failNext.set(
      "workspace_create",
      refuse({ kind: "validation", message: "the name is too long" }),
    );
    await dialog.getByRole("button", { name: "Create workspace", exact: true }).click();
    await expect.element(dialog.getByRole("alert")).toHaveTextContent("the name is too long");

    await name.fill("Fourth");
    await expect.element(dialog.getByRole("alert")).not.toBeInTheDocument();
  });

  it("sends the create again after a refusal of the core once the name is changed", async () => {
    const shell = seed();
    await renderApp();
    const dialog = await openDialog();
    shell.state.failNext.set(
      "workspace_create",
      refuse({ kind: "validation", message: "invalid: the name is too long" }),
    );
    const name = dialog.getByRole("textbox", { name: "Name", exact: true });
    await name.fill("Third");
    await dialog.getByRole("button", { name: "Create workspace", exact: true }).click();
    await expect
      .element(dialog.getByRole("alert").getByText("invalid: the name is too long", { exact: true }))
      .toBeInTheDocument();

    await name.fill("Fourth");
    await dialog.getByRole("button", { name: "Create workspace", exact: true }).click();
    await expect.poll(() => shell.callsOf("workspace_create")).toHaveLength(2);
    await expect.element(trigger("Fourth")).toBeInTheDocument();
  });

  it("says that a workspace was created and could not be opened", async () => {
    const shell = seed();
    await renderApp();
    const dialog = await openDialog();
    shell.state.failNext.set(
      "workspace_open",
      refuse({ kind: "storage", message: "the workspace is damaged" }),
    );
    await dialog.getByRole("textbox", { name: "Name", exact: true }).fill("Third");
    await dialog.getByRole("button", { name: "Create workspace", exact: true }).click();
    await expect
      .element(
        dialog.getByText(
          'The workspace "Third" was created but could not be opened: the workspace is damaged',
          { exact: true },
        ),
      )
      .toBeInTheDocument();
    // Nothing was switched: the dialog goes and the first workspace is still the open one.
    await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
    await expect.element(trigger()).toBeInTheDocument();
    expect(shell.state.openWorkspaceId).toBe("w1");
  });
});

describe("renaming the open workspace", () => {
  async function openDialog() {
    await openMenu();
    await page.getByRole("menuitem", { name: "Rename workspace…", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "Rename workspace", exact: true });
    await expect.element(dialog).toBeInTheDocument();
    return dialog;
  }

  it("sends RenameWorkspace and shows the new name", async () => {
    const shell = seed();
    await renderApp();
    const dialog = await openDialog();
    const name = dialog.getByRole("textbox", { name: "Name", exact: true });
    await expect.element(name).toHaveValue("My workspace");
    await name.fill("Renamed");
    await dialog.getByRole("button", { name: "Rename", exact: true }).click();

    await expect.element(trigger("Renamed")).toBeInTheDocument();
    expect(shell.callsOf("core_execute:rename_workspace").map((call) => call.payload)).toEqual([
      { command: { type: "rename_workspace", name: "Renamed" } },
    ]);
    await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
  });

  it("sends the rename again after a refusal of the core once the name is changed", async () => {
    const shell = seed();
    await renderApp();
    const dialog = await openDialog();
    shell.state.failNext.set(
      "core_execute:rename_workspace",
      refuse({ kind: "validation", message: "invalid: the name is too long" }),
    );
    const name = dialog.getByRole("textbox", { name: "Name", exact: true });
    await name.fill("Renamed");
    await dialog.getByRole("button", { name: "Rename", exact: true }).click();
    await expect
      .element(dialog.getByRole("alert").getByText("invalid: the name is too long", { exact: true }))
      .toBeInTheDocument();

    await name.fill("Renamed again");
    await dialog.getByRole("button", { name: "Rename", exact: true }).click();
    await expect.poll(() => shell.callsOf("core_execute:rename_workspace")).toHaveLength(2);
    await expect.element(trigger("Renamed again")).toBeInTheDocument();
  });

  it("shows the refusal of the core and keeps the name", async () => {
    const shell = seed();
    await renderApp();
    const dialog = await openDialog();
    shell.state.failNext.set(
      "core_execute:rename_workspace",
      refuse({
        kind: "read_only",
        doc_version: 3,
        supported: 2,
        message: "the workspace is read-only",
      }),
    );
    await dialog.getByRole("textbox", { name: "Name", exact: true }).fill("Renamed");
    await dialog.getByRole("button", { name: "Rename", exact: true }).click();
    await expect
      .element(dialog.getByRole("alert").getByText("the workspace is read-only", { exact: true }))
      .toBeInTheDocument();
    await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
    await expect.element(trigger()).toBeInTheDocument();
  });
});

/** Waits out the exit transition of a dialog, so that a dialog that was dismissed is gone. */
function settled(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 400));
}

/** Tries Cancel, the close button and Escape on `dialog`, and sees that it stays open. */
async function tryToDismiss(dialog: ReturnType<typeof page.getByRole>) {
  await expect.element(page.getByRole("button", { name: "Cancel", exact: true })).toBeDisabled();
  await expect.element(page.getByRole("button", { name: "Close", exact: true })).toBeDisabled();
  await userEvent.keyboard("{Escape}");
  await settled();
  await expect.element(dialog).toBeInTheDocument();
}

describe("dismissing a workspace dialog while its command runs", () => {
  it("keeps the new workspace dialog open until the workspace is created and opened", async () => {
    const shell = seed();
    await renderApp();
    await openMenu();
    await page.getByRole("menuitem", { name: "New workspace…", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "New workspace", exact: true });
    await dialog.getByRole("textbox", { name: "Name", exact: true }).fill("Third");
    const release = hold(shell, "workspace_create");
    await dialog.getByRole("button", { name: "Create workspace", exact: true }).click();

    await tryToDismiss(dialog);
    release();
    await expect.element(dialog).not.toBeInTheDocument();
    await expect.element(trigger("Third")).toBeInTheDocument();
    expect(shell.callsOf("workspace_create")).toHaveLength(1);
  });

  it("can dismiss the new workspace dialog again once the command is refused", async () => {
    const shell = seed();
    await renderApp();
    await openMenu();
    await page.getByRole("menuitem", { name: "New workspace…", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "New workspace", exact: true });
    await dialog.getByRole("textbox", { name: "Name", exact: true }).fill("Third");
    shell.state.failNext.set(
      "workspace_create",
      refuse({ kind: "validation", message: "the name is too long" }),
    );
    const release = hold(shell, "workspace_create");
    await dialog.getByRole("button", { name: "Create workspace", exact: true }).click();

    await tryToDismiss(dialog);
    release();
    await expect
      .element(dialog.getByRole("alert").getByText("the name is too long", { exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Cancel", exact: true })).toBeEnabled();
    await userEvent.keyboard("{Escape}");
    await expect.element(dialog).not.toBeInTheDocument();
  });

  it("keeps the rename workspace dialog open until the command is answered", async () => {
    const shell = seed();
    await renderApp();
    await openMenu();
    await page.getByRole("menuitem", { name: "Rename workspace…", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "Rename workspace", exact: true });
    await dialog.getByRole("textbox", { name: "Name", exact: true }).fill("Renamed");
    const release = hold(shell, "core_execute:rename_workspace");
    await dialog.getByRole("button", { name: "Rename", exact: true }).click();

    await tryToDismiss(dialog);
    release();
    await expect.element(dialog).not.toBeInTheDocument();
    await expect.element(trigger("Renamed")).toBeInTheDocument();
    expect(shell.callsOf("core_execute:rename_workspace")).toHaveLength(1);
  });

  it("can dismiss the rename workspace dialog again once the command is refused", async () => {
    const shell = seed();
    await renderApp();
    await openMenu();
    await page.getByRole("menuitem", { name: "Rename workspace…", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "Rename workspace", exact: true });
    await dialog.getByRole("textbox", { name: "Name", exact: true }).fill("Renamed");
    shell.state.failNext.set(
      "core_execute:rename_workspace",
      refuse({ kind: "validation", message: "invalid: the name is too long" }),
    );
    const release = hold(shell, "core_execute:rename_workspace");
    await dialog.getByRole("button", { name: "Rename", exact: true }).click();

    await tryToDismiss(dialog);
    release();
    await expect
      .element(dialog.getByRole("alert").getByText("invalid: the name is too long", { exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Cancel", exact: true })).toBeEnabled();
    await userEvent.keyboard("{Escape}");
    await expect.element(dialog).not.toBeInTheDocument();
  });
});

describe("the menu in a read-only workspace", () => {
  it("disables Rename workspace and keeps New workspace and the other workspaces usable", async () => {
    const shell = seed([summary("w2", "Second")], { readOnly: true });
    await renderApp();
    await openMenu();
    await expect
      .element(page.getByRole("menuitem", { name: "Rename workspace…", exact: true }))
      .toHaveAttribute("aria-disabled", "true");
    await expect
      .element(page.getByRole("menuitem", { name: "New workspace…", exact: true }))
      .not.toHaveAttribute("aria-disabled", "true");
    await expect
      .element(page.getByRole("menuitem", { name: "Second", exact: true }))
      .not.toHaveAttribute("aria-disabled", "true");
    expect(shell.callsOf("core_execute")).toHaveLength(0);
  });

  it("offers Rename workspace in a writable one", async () => {
    seed();
    await renderApp();
    await openMenu();
    await expect
      .element(page.getByRole("menuitem", { name: "Rename workspace…", exact: true }))
      .not.toHaveAttribute("aria-disabled", "true");
  });
});
