// The dialogs, the menu and their backdrops are sized by the stylesheet; without it an inert
// backdrop can cover the page. With it the sidebar is hidden below the `md` breakpoint, so the
// tests run in a viewport above it.
import "@/styles/globals.css";
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import type { WorkflowId } from "@/lib/bindings.gen";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node, refuse, workflow } from "@/test/mock-core";

type Shell = ReturnType<typeof installMockCore>;

const OLD = "018f0000-0000-7000-8000-0000000000a1";
const NEW = "018f0000-0000-7000-8000-0000000000a2";
const KEY_TAKEN = "invalid: the key prefix KEEL is already used by a project";
const KEY_INVALID = 'invalid: not a project key (2 to 10 uppercase ASCII letters): "K"';
const TITLE_EMPTY = "invalid: the title is empty";
const READ_ONLY =
  "the document has schema version 9; this Keel supports up to 2 and opens it read-only";

function named(id: WorkflowId, name: string, createdAt: number) {
  const created = workflow(id, [{ id: `${id}-s1`, name: "To do", category: "todo", color: "#6b7280" }]);
  created.name = name;
  created.audit.created_at = createdAt;
  return created;
}

/** A shell with the project `KEEL` and two workflows, the older one listed second. */
function seed(): Shell {
  const shell = installMockCore();
  shell.state.projects.push(node("p1", "project", "KEEL", "Keel"));
  shell.state.workflows.push(named(NEW, "Newer flow", 20), named(OLD, "Original flow", 10));
  return shell;
}

const nameInput = () => page.getByRole("textbox", { name: "Name", exact: true });
const keyInput = () => page.getByRole("textbox", { name: "Key prefix", exact: true });
const create = () => page.getByRole("button", { name: "Create project", exact: true });

async function openDialog(path = "/") {
  const app = await renderApp(path);
  await page.getByRole("button", { name: "New project", exact: true }).click();
  await expect.element(nameInput()).toBeInTheDocument();
  return app;
}

/** The error text shown at the field labelled `label`, or `null`. */
function errorAt(label: string): string | null {
  for (const element of document.querySelectorAll("[data-slot=field]")) {
    if (element.querySelector("[data-slot=field-label]")?.textContent === label) {
      return element.querySelector("[data-slot=field-error]")?.textContent ?? null;
    }
  }
  return null;
}

const sentCommands = (shell: Shell) =>
  shell
    .callsOf("core_execute:create_project")
    .map((call) => (call.payload as { command: unknown }).command);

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

describe("creating a project", () => {
  it("sends the name, key prefix and workflow, and opens the new project", async () => {
    const shell = seed();
    const { router } = await openDialog();
    await nameInput().fill("Website redesign");
    await expect.element(keyInput()).toHaveValue("WR");
    await create().click();

    await expect.poll(() => sentCommands(shell).length).toBe(1);
    // The workflow starts as the oldest live one, not the first one listed.
    expect(sentCommands(shell)[0]).toEqual({
      type: "create_project",
      name: "Website redesign",
      key_prefix: "WR",
      workflow: OLD,
    });
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p2/list");
    await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
    await expect
      .element(page.getByRole("link", { name: "WR Website redesign", exact: true }))
      .toHaveAttribute("aria-current", "page");
  });

  it("sends the workflow that was chosen", async () => {
    const shell = seed();
    await openDialog();
    await nameInput().fill("Mobile app");
    await page.getByRole("combobox", { name: "Workflow", exact: true }).click();
    await page.getByRole("option", { name: "Newer flow", exact: true }).click();
    await create().click();
    await expect.poll(() => sentCommands(shell).length).toBe(1);
    expect(sentCommands(shell)[0]).toMatchObject({ key_prefix: "MA", workflow: NEW });
  });

  it("opens the dialog from the sidebar of a workspace without projects", async () => {
    const shell = installMockCore();
    shell.state.workflows.push(named(OLD, "Original flow", 10));
    await renderApp();
    await expect.element(page.getByText("No projects yet", { exact: true })).toBeInTheDocument();
    await page.elementLocator(document.querySelector("[data-slot=sidebar]") as HTMLElement).getByRole("button", { name: "New project", exact: true }).click();
    await expect.element(nameInput()).toBeInTheDocument();
  });
});

describe("the key prefix", () => {
  it("follows the typed name until the user edits it, and stays as edited", async () => {
    const shell = seed();
    await openDialog();
    await nameInput().fill("Keel");
    await expect.element(keyInput()).toHaveValue("KEEL");
    await nameInput().fill("Website redesign");
    await expect.element(keyInput()).toHaveValue("WR");

    await keyInput().fill("SITE");
    await nameInput().fill("Website redesign 2");
    await nameInput().fill("Something else entirely");
    await expect.element(keyInput()).toHaveValue("SITE");

    await create().click();
    await expect.poll(() => sentCommands(shell).length).toBe(1);
    expect(sentCommands(shell)[0]).toMatchObject({ name: "Something else entirely", key_prefix: "SITE" });
  });

  it("stays as edited when the user empties it", async () => {
    seed();
    await openDialog();
    await nameInput().fill("Keel");
    await keyInput().fill("");
    await nameInput().fill("Website");
    await expect.element(keyInput()).toHaveValue("");
  });
});

describe("a refusal of the core", () => {
  it("shows a key prefix that is taken at the key prefix, keeps the dialog and the values, and sends again unchanged", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:create_project",
      refuse({ kind: "validation", message: KEY_TAKEN }),
    );
    const { router } = await openDialog();
    await nameInput().fill("Keel again");
    await keyInput().fill("keel");
    await create().click();

    await expect.poll(() => errorAt("Key prefix")).toBe(KEY_TAKEN);
    expect(errorAt("Name")).toBeNull();
    expect(errorAt("Workflow")).toBeNull();
    await expect.element(nameInput()).toHaveValue("Keel again");
    await expect.element(keyInput()).toHaveValue("keel");
    await expect.element(page.getByRole("dialog", { name: "New project" })).toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/");

    // The next submit is sent, with no edit in between.
    await create().click();
    await expect.poll(() => sentCommands(shell).length).toBe(2);
    expect(sentCommands(shell)[1]).toEqual(sentCommands(shell)[0]);
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p2/list");
  });

  it("shows an invalid key prefix at the key prefix, and the corrected one goes through", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:create_project",
      refuse({ kind: "validation", message: KEY_INVALID }),
    );
    const { router } = await openDialog();
    await nameInput().fill("K");
    await keyInput().fill("k");
    await create().click();

    await expect.poll(() => errorAt("Key prefix")).toBe(KEY_INVALID);
    expect(errorAt("Name")).toBeNull();
    await expect.element(nameInput()).toHaveValue("K");
    await expect.element(page.getByRole("dialog", { name: "New project" })).toBeInTheDocument();

    await keyInput().fill("KB");
    await create().click();
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p2/list");
    expect(sentCommands(shell).map((command) => (command as { key_prefix: string }).key_prefix)).toEqual([
      "k",
      "KB",
    ]);
  });

  it("shows a blank name at the name and keeps the key prefix that was typed", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:create_project",
      refuse({ kind: "validation", message: TITLE_EMPTY }),
    );
    await openDialog();
    await nameInput().fill("   ");
    await keyInput().fill("BLNK");
    await create().click();

    await expect.poll(() => errorAt("Name")).toBe(TITLE_EMPTY);
    expect(errorAt("Key prefix")).toBeNull();
    await expect.element(keyInput()).toHaveValue("BLNK");
    await expect.element(page.getByRole("dialog", { name: "New project" })).toBeInTheDocument();
    expect(sentCommands(shell)[0]).toMatchObject({ name: "" });
  });

  it("clears the refusal at the name, and at the key prefix, when that input is edited", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:create_project",
      refuse({ kind: "validation", message: TITLE_EMPTY }),
    );
    await openDialog();
    await nameInput().fill("   ");
    await keyInput().fill("BLNK");
    await create().click();
    await expect.poll(() => errorAt("Name")).toBe(TITLE_EMPTY);
    await expect.element(nameInput()).toHaveAttribute("aria-invalid", "true");

    await nameInput().fill("Blank");
    await expect.poll(() => errorAt("Name") ?? "").toBe("");
    await expect.element(nameInput()).not.toHaveAttribute("aria-invalid", "true");

    shell.state.failNext.set(
      "core_execute:create_project",
      refuse({ kind: "validation", message: KEY_INVALID }),
    );
    await keyInput().fill("k");
    await create().click();
    await expect.poll(() => errorAt("Key prefix")).toBe(KEY_INVALID);
    await expect.element(keyInput()).toHaveAttribute("aria-invalid", "true");

    await keyInput().fill("KB");
    await expect.poll(() => errorAt("Key prefix") ?? "").toBe("");
    await expect.element(keyInput()).not.toHaveAttribute("aria-invalid", "true");
  });

  it("keeps a refusal that is about no input while an input is edited", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:create_project",
      refuse({ kind: "storage", message: "storage: the workspace could not be written" }),
    );
    await openDialog();
    await nameInput().fill("Keep me");
    await create().click();
    await expect
      .element(page.getByRole("alert"))
      .toHaveTextContent("storage: the workspace could not be written");

    await nameInput().fill("Keep me too");
    await expect
      .element(page.getByRole("alert"))
      .toHaveTextContent("storage: the workspace could not be written");
  });

  it("shows a refusal that is about no input as a message of the form, with the values kept", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:create_project",
      refuse({ kind: "storage", message: "storage: the workspace could not be written" }),
    );
    await openDialog();
    await nameInput().fill("Keep me");
    await create().click();
    await expect
      .element(page.getByRole("alert"))
      .toHaveTextContent("storage: the workspace could not be written");
    expect(errorAt("Name")).toBeNull();
    expect(errorAt("Key prefix")).toBeNull();
    await expect.element(nameInput()).toHaveValue("Keep me");
  });

  it("shows a read-only workspace as a toast, with the dialog and the values kept", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:create_project",
      refuse({ kind: "read_only", doc_version: 9, supported: 2, message: READ_ONLY }),
    );
    const { router } = await openDialog();
    await nameInput().fill("Keep me");
    await create().click();

    await expect.element(page.getByText("This workspace is read-only", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText(READ_ONLY, { exact: true })).toBeInTheDocument();
    expect(errorAt("Name")).toBeNull();
    expect(errorAt("Key prefix")).toBeNull();
    expect(page.getByRole("alert").elements()).toEqual([]);
    await expect.element(nameInput()).toHaveValue("Keep me");
    expect(router.state.location.pathname).toBe("/");
  });
});

describe("loading the workflows", () => {
  it("shows a loading state, then the form", async () => {
    const shell = seed();
    let release = () => {};
    shell.state.gates.set(
      "core_query:list_workflows",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderApp();
    await page.getByRole("button", { name: "New project", exact: true }).click();
    await expect.element(page.getByRole("status", { name: "Loading the form" })).toBeInTheDocument();
    expect(nameInput().elements()).toEqual([]);
    release();
    await expect.element(nameInput()).toBeInTheDocument();
  });

  it("shows why the workflows could not be read, and loads the form on a retry", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_query:list_workflows",
      refuse({ kind: "storage", message: "The workflows could not be read." }),
    );
    await renderApp();
    await page.getByRole("button", { name: "New project", exact: true }).click();
    await expect.element(page.getByText("The workflows could not be read.")).toBeInTheDocument();
    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(nameInput()).toBeInTheDocument();
  });

  it("keeps the form and what was typed when a refresh of the workflows fails, and retries from there", async () => {
    const shell = seed();
    await openDialog();
    await nameInput().fill("Website relaunch");
    await expect.element(keyInput()).toHaveValue("WR");

    shell.state.failNext.set(
      "core_query:list_workflows",
      refuse({ kind: "storage", message: "The workflows could not be read." }),
    );
    await shell.emitChange();
    const dialog = page.getByRole("dialog", { name: "New project" });
    await expect.element(dialog.getByText("The workflows could not be read.")).toBeInTheDocument();
    await expect.element(nameInput()).toHaveValue("Website relaunch");
    await expect.element(keyInput()).toHaveValue("WR");
    await expect.element(create()).toBeEnabled();

    await dialog.getByRole("button", { name: "Try again" }).click();
    await expect
      .element(dialog.getByText("The workflows could not be read."))
      .not.toBeInTheDocument();
    await expect.element(nameInput()).toHaveValue("Website relaunch");
    await create().click();
    await expect.poll(() => sentCommands(shell).length).toBe(1);
  });
});

describe("dismissing the dialog while the project is created", () => {
  /** Holds the answers of the call `key` until `release` is called. */
  function hold(shell: Shell, key: string) {
    let release: () => void = () => {};
    shell.state.gates.set(
      key,
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    return () => release();
  }

  const cancel = () => page.getByRole("button", { name: "Cancel", exact: true });
  const close = () => page.getByRole("button", { name: "Close", exact: true });
  const dialog = () => page.getByRole("dialog", { name: "New project" });

  /** Tries Cancel, the close button and Escape, and sees that the dialog stays open. */
  async function tryToDismiss() {
    await expect.element(cancel()).toBeDisabled();
    await expect.element(close()).toBeDisabled();
    await userEvent.keyboard("{Escape}");
    await new Promise((resolve) => setTimeout(resolve, 400));
    await expect.element(dialog()).toBeInTheDocument();
  }

  it("ignores Cancel, the close button and Escape until the command is answered, then opens the project", async () => {
    const shell = seed();
    const { router } = await openDialog();
    await nameInput().fill("Website redesign");
    const release = hold(shell, "core_execute:create_project");
    await create().click();

    await tryToDismiss();
    expect(router.state.location.pathname).toBe("/");

    release();
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p2/list");
    await expect.element(dialog()).not.toBeInTheDocument();
    expect(sentCommands(shell)).toHaveLength(1);
  });

  it("stays undismissable until the project list has been read again", async () => {
    const shell = seed();
    const { router } = await openDialog();
    await nameInput().fill("Website redesign");
    const release = hold(shell, "core_query:list_projects");
    await create().click();
    await expect.poll(() => sentCommands(shell).length).toBe(1);
    await expect.poll(() => shell.callsOf("core_query:list_projects").length).toBeGreaterThan(1);

    await tryToDismiss();
    expect(router.state.location.pathname).toBe("/");

    release();
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p2/list");
    await expect.element(dialog()).not.toBeInTheDocument();
  });

  it("can be dismissed again once the command is refused", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:create_project",
      refuse({ kind: "validation", message: KEY_TAKEN }),
    );
    await openDialog();
    await nameInput().fill("Keel again");
    await keyInput().fill("keel");
    const release = hold(shell, "core_execute:create_project");
    await create().click();

    await tryToDismiss();
    release();
    await expect.poll(() => errorAt("Key prefix")).toBe(KEY_TAKEN);
    await expect.element(cancel()).toBeEnabled();
    await userEvent.keyboard("{Escape}");
    await expect.element(dialog()).not.toBeInTheDocument();
  });
});
