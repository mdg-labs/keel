// The dialogs and their backdrops are sized by the stylesheet; without it an inert backdrop can
// cover the page. With it the sidebar is hidden below the `md` breakpoint, so the tests run in a
// viewport above it.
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

const STARTUP_MESSAGE = "the workspace is damaged";

/**
 * A shell whose start failed: the first workspace of the data folder, `w1`, is damaged and
 * nothing else is open. `others` are the other workspaces of the folder.
 */
function seedFailedStart(others: WorkspaceSummary_Serialize[] = []): Shell {
  const shell = installMockCore();
  shell.state.startupError = { kind: "startup", message: STARTUP_MESSAGE };
  shell.state.workspaces.splice(
    0,
    1,
    summary("w1", null, { problem: "the document does not load" }),
    ...others,
  );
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

const row = (name: string) => page.getByRole("button", { name, exact: true });
const trigger = (name: string) => page.getByRole("button", { name, exact: true });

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

describe("the workspaces the error of a failed start offers", () => {
  it("says why a workspace is read from an older snapshot, and lets it be chosen", async () => {
    seedFailedStart([
      summary("w2", null, { read_only: true, damaged_snapshot: "the newest snapshot is damaged" }),
    ]);
    await renderApp();

    const behind = row("w2 Read-only the newest snapshot is damaged");
    await expect.element(behind).toBeEnabled();
  });

  it("lists the workspaces of the data folder next to Try again, badges a read-only one and disables one that cannot be read, with the problem", async () => {
    const shell = seedFailedStart([
      summary("w2", "Second"),
      summary("w3", "Newer", { read_only: true }),
      summary(null, null, { problem: "the folder is a link; links are not followed" }),
    ]);
    await renderApp();

    const alert = page.getByRole("alert").first();
    await expect
      .element(alert.getByText("The workspace could not be opened", { exact: true }))
      .toBeInTheDocument();
    await expect
      .element(alert.getByText(STARTUP_MESSAGE, { exact: true }))
      .toBeInTheDocument();
    await expect
      .element(alert.getByRole("button", { name: "Try again", exact: true }))
      .toBeInTheDocument();

    const second = row("Second");
    await expect.element(second).toBeInTheDocument();
    await expect.element(second).toBeEnabled();
    const newer = row("Newer Read-only");
    await expect.element(newer).toBeEnabled();
    await expect.element(newer.getByText("Read-only", { exact: true })).toBeInTheDocument();
    // The damaged workspace is listed too; a workspace that cannot be read is named by its folder,
    // shows why and cannot be chosen.
    const damaged = row("w1 the document does not load");
    await expect.element(damaged).toBeDisabled();
    const linked = row("folder the folder is a link; links are not followed");
    await expect.element(linked).toBeDisabled();
    await expect
      .element(page.getByRole("button", { name: "New workspace…", exact: true }))
      .toBeEnabled();

    await damaged.click({ force: true });
    await linked.click({ force: true });
    expect(shell.callsOf("workspace_open")).toEqual([]);
    // Nothing of an open workspace is on screen: no sidebar, and the palette is not there.
    expect(document.querySelector("[data-slot=sidebar]")).toBeNull();
    await userEvent.keyboard("{Control>}k{/Control}");
    await new Promise((resolve) => setTimeout(resolve, 100));
    expect(page.getByRole("dialog").elements()).toEqual([]);
  });

  it("shows a loading state while the list is read, and not an empty one", async () => {
    const shell = seedFailedStart([summary("w2", "Second")]);
    const release = hold(shell, "workspaces_list");
    await renderApp();
    await expect
      .element(page.getByRole("status", { name: "Loading workspaces", exact: true }))
      .toBeInTheDocument();
    const loading = page.getByRole("status", { name: "Loading workspaces", exact: true }).element();
    expect(loading.querySelectorAll("[data-slot=skeleton]").length).toBeGreaterThan(0);
    expect(loading.querySelectorAll(".animate-spin")).toHaveLength(0);
    expect(page.getByRole("button", { name: "New workspace…" }).elements()).toEqual([]);
    release();
    await expect.element(row("Second")).toBeInTheDocument();
    await expect
      .element(page.getByRole("status", { name: "Loading workspaces", exact: true }))
      .not.toBeInTheDocument();
  });

  it("shows the spinner of a switch inside the button that was pressed, and nowhere else", async () => {
    const shell = seedFailedStart([summary("w2", "Second"), summary("w3", "Third")]);
    const release = hold(shell, "workspace_open");
    await renderApp();
    await row("Second").click();

    await expect
      .poll(() => document.querySelectorAll("button[data-loading] .animate-spin").length)
      .toBe(1);
    expect(document.querySelectorAll(".animate-spin")).toHaveLength(1);
    expect(document.querySelector("button[data-loading]")?.textContent).toContain("Second");
    expect(page.getByText("Opening the workspace").elements()).toEqual([]);
    release();
    await expect.element(page.getByRole("link", { name: "KEEL Keel", exact: true })).toBeInTheDocument();
  });

  it("opens the chosen workspace, tells the client its ID and shows it from the start page", async () => {
    const shell = seedFailedStart([summary("w2", "Second")]);
    shell.state.projects.splice(0, 1, node("p9", "project", "OTHER", "Other"));
    const { router, client } = await renderApp("/projects/p1/list");
    storeLastOpen({ projectId: "p1", view: "list" });
    await row("Second").click();

    await expect.element(trigger("Second")).toBeInTheDocument();
    await expect
      .element(page.getByRole("link", { name: "OTHER Other", exact: true }))
      .toBeInTheDocument();
    expect(shell.callsOf("workspace_open").map((call) => call.payload)).toEqual([{ id: "w2" }]);
    expect(router.state.location.pathname).toBe("/");
    expect(readLastOpen()).toBeNull();
    expect(client.getQueryData(["workspace-info"])).toMatchObject({ workspace: { id: "w2" } });
    // Every core call of the shown workspace names it; none went out before it was opened.
    const named = shell.callsOf("core_query:list_projects").map((call) => call.workspace);
    expect(named.length).toBeGreaterThan(0);
    expect(named.every((workspace) => workspace === "w2")).toBe(true);
    await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
  });

  it("shows a failed open as an error under the list and the next try works", async () => {
    const shell = seedFailedStart([summary("w2", "Second")]);
    await renderApp();
    await expect.element(row("Second")).toBeInTheDocument();
    shell.state.failNext.set(
      "workspace_open",
      refuse({ kind: "storage", message: "that workspace is damaged too" }),
    );
    await row("Second").click();

    await expect
      .element(page.getByText("That workspace could not be opened", { exact: true }))
      .toBeInTheDocument();
    await expect
      .element(page.getByText("that workspace is damaged too", { exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByText(STARTUP_MESSAGE, { exact: true })).toBeInTheDocument();
    expect(document.querySelector("[data-slot=sidebar]")).toBeNull();

    await row("Second").click();
    await expect.element(trigger("Second")).toBeInTheDocument();
    expect(shell.state.openWorkspaceId).toBe("w2");
  });

  it("creates a workspace from it, opens it and shows it", async () => {
    const shell = seedFailedStart();
    const { router } = await renderApp();
    await page.getByRole("button", { name: "New workspace…", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "New workspace", exact: true });
    await expect.element(dialog).toBeInTheDocument();
    await dialog.getByRole("textbox", { name: "Name", exact: true }).fill("  Third  ");
    await dialog.getByRole("button", { name: "Create workspace", exact: true }).click();

    await expect.element(trigger("Third")).toBeInTheDocument();
    expect(shell.callsOf("workspace_create").map((call) => call.payload)).toEqual([
      { name: "Third" },
    ]);
    expect(shell.callsOf("workspace_open").map((call) => call.payload)).toEqual([{ id: "w2" }]);
    expect(router.state.location.pathname).toBe("/");
    await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
    const named = shell.callsOf("core_query:list_projects").map((call) => call.workspace);
    expect(named.length).toBeGreaterThan(0);
    expect(named.every((workspace) => workspace === "w2")).toBe(true);
  });

  it("does not promise the new workspace a first person while no workspace can be read", async () => {
    seedFailedStart();
    await renderApp();
    await page.getByRole("button", { name: "New workspace…", exact: true }).click();

    await expect
      .element(page.getByRole("dialog", { name: "New workspace", exact: true }))
      .toHaveAccessibleDescription("The new workspace starts empty and opens right away.");
  });

  it("offers New workspace when the folder holds no other workspace", async () => {
    seedFailedStart();
    await renderApp();
    await expect
      .element(page.getByRole("button", { name: "New workspace…", exact: true }))
      .toBeEnabled();
    expect(page.getByText("Open another workspace").elements()).toHaveLength(1);
  });

  it("shows a failed list as an error with its own retry while Try again of the window stays usable", async () => {
    const shell = seedFailedStart([summary("w2", "Second")]);
    shell.state.failNext.set(
      "workspaces_list",
      refuse({ kind: "storage", message: "cannot list the workspaces: access denied" }),
    );
    await renderApp();

    await expect
      .element(page.getByText("The workspaces could not be loaded", { exact: true }))
      .toBeInTheDocument();
    await expect
      .element(page.getByText("cannot list the workspaces: access denied", { exact: true }))
      .toBeInTheDocument();
    // An error is not an empty list, and nothing is offered that the list would have to name.
    expect(page.getByText("Open another workspace").elements()).toEqual([]);
    expect(page.getByRole("button", { name: "New workspace…" }).elements()).toEqual([]);
    await expect.element(page.getByText(STARTUP_MESSAGE, { exact: true })).toBeInTheDocument();

    // The retry of the list reads it again.
    const listRetry = page
      .getByRole("alert")
      .filter({ hasText: "The workspaces could not be loaded" })
      .getByRole("button", { name: "Try again", exact: true });
    await listRetry.click();
    await expect.element(row("Second")).toBeInTheDocument();

    // The retry of the window starts again, and works once the cause is gone.
    shell.state.workspaces[0] = summary("w1", "My workspace");
    shell.state.startupFixed = true;
    await page
      .getByRole("alert")
      .first()
      .getByRole("button", { name: "Try again", exact: true })
      .click();
    await expect.element(trigger("My workspace")).toBeInTheDocument();
  });

  it("still starts again from Try again of the window when the list has failed", async () => {
    const shell = seedFailedStart();
    shell.state.failNext.set(
      "workspaces_list",
      refuse({ kind: "storage", message: "cannot list the workspaces: access denied" }),
    );
    shell.state.workspaces[0] = summary("w1", "My workspace");
    await renderApp();
    await expect
      .element(page.getByText("cannot list the workspaces: access denied", { exact: true }))
      .toBeInTheDocument();

    shell.state.startupFixed = true;
    await page
      .getByRole("alert")
      .first()
      .getByRole("button", { name: "Try again", exact: true })
      .click();
    await expect.element(trigger("My workspace")).toBeInTheDocument();
    await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
  });
});
