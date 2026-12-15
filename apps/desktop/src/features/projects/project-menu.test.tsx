// The menu, the dialogs and their backdrops are sized by the stylesheet; without it an inert
// backdrop can cover the page. With it the sidebar is hidden below the `md` breakpoint, so the
// tests run in a viewport above it.
import "@/styles/globals.css";
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { LAST_OPEN_KEY } from "@/features/shell/device-state";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node, refuse } from "@/test/mock-core";

type Shell = ReturnType<typeof installMockCore>;

const TITLE_EMPTY = "invalid: the title is empty";
const TITLE_LONG = "invalid: the title has 501 characters, more than 500";
const ALREADY_DELETED = "invalid: project p1 is already deleted";
const READ_ONLY =
  "the document has schema version 9; this Keel supports up to 2 and opens it read-only";

function seed(options: { readOnly?: boolean } = {}): Shell {
  const shell = installMockCore(options);
  shell.state.projects.push(
    node("p1", "project", "KEEL", "Keel"),
    node("p2", "project", "WEB", "Website"),
  );
  return shell;
}

const keel = () => page.getByRole("link", { name: "KEEL Keel", exact: true });
const website = () => page.getByRole("link", { name: "WEB Website", exact: true });
/** Whether the sidebar still lists the project; a modal dialog hides the sidebar from role queries. */
const listed = (key: string) =>
  document.querySelector("[data-slot=sidebar]")?.textContent?.includes(key) ?? false;
const nameInput = () => page.getByRole("textbox", { name: "Name", exact: true });

async function chooseFromMenu(link: ReturnType<typeof keel>, action: string) {
  await expect.element(link).toBeInTheDocument();
  await link.click({ button: "right" });
  await page.getByRole("menuitem", { name: action, exact: true }).click();
}

function errorAt(label: string): string | null {
  for (const element of document.querySelectorAll("[data-slot=field]")) {
    if (element.querySelector("[data-slot=field-label]")?.textContent === label) {
      return element.querySelector("[data-slot=field-error]")?.textContent ?? null;
    }
  }
  return null;
}

const commandsOf = (shell: Shell, key: string) =>
  shell.callsOf(key).map((call) => (call.payload as { command: unknown }).command);

/** Waits out the exit transition of a dialog, so that a dialog that was dismissed is gone. */
function settled(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 400));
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

describe("the context menu of a project", () => {
  it("offers Project settings, Rename and Delete", async () => {
    seed();
    await renderApp();
    await expect.element(keel()).toBeInTheDocument();
    await keel().click({ button: "right" });
    await expect
      .element(page.getByRole("menuitem", { name: "Project settings", exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByRole("menuitem", { name: "Rename…", exact: true })).toBeInTheDocument();
    await expect.element(page.getByRole("menuitem", { name: "Delete…", exact: true })).toBeInTheDocument();
  });
});

describe("the actions menu of a project", () => {
  const actions = (title: string) =>
    page.getByRole("button", { name: `Actions for ${title}`, exact: true });

  it("shows on hover and on keyboard focus of the row, not otherwise", async () => {
    seed();
    await renderApp();
    await expect.element(actions("Keel")).toBeInTheDocument();
    const opacity = (title: string) => getComputedStyle(actions(title).element()).opacity;
    // The pointer stays where an earlier test left it: move it off the rows first.
    await page.getByRole("link", { name: "Search", exact: true }).hover();
    await expect.poll(() => opacity("Keel")).toBe("0");

    keel().element().focus();
    await expect.poll(() => opacity("Keel")).toBe("1");
    expect(opacity("Website")).toBe("0");

    (document.activeElement as HTMLElement).blur();
    await expect.poll(() => opacity("Keel")).toBe("0");
    await website().hover();
    await expect.poll(() => opacity("Website")).toBe("1");
  });

  it("has a tooltip and offers what the context menu offers", async () => {
    seed();
    await renderApp();
    await actions("Keel").hover();
    await expect.element(page.getByText("Project actions", { exact: true })).toBeInTheDocument();

    await actions("Keel").click();
    for (const name of ["Project settings", "Rename…", "Change key prefix…", "Delete…"]) {
      await expect.element(page.getByRole("menuitem", { name, exact: true })).toBeInTheDocument();
    }
    await page.getByRole("menuitem", { name: "Rename…", exact: true }).click();
    await expect.element(nameInput()).toHaveValue("Keel");
  });

  it("opens the settings page of its own project", async () => {
    seed();
    await renderApp();
    await actions("Website").click();
    await page.getByRole("menuitem", { name: "Project settings", exact: true }).click();
    await expect
      .element(page.getByRole("heading", { level: 1, name: "Settings", exact: true }))
      .toBeInTheDocument();
    await expect
      .element(page.getByRole("link", { name: "Website", exact: true }))
      .toHaveAttribute("href", "/projects/p2/list");
  });
});

describe("the project settings entry", () => {
  it("opens the settings page of the project it was opened on", async () => {
    seed();
    await renderApp();
    await expect.element(website()).toBeInTheDocument();
    await website().click({ button: "right" });
    await page.getByRole("menuitem", { name: "Project settings", exact: true }).click();
    await expect
      .element(page.getByRole("heading", { level: 1, name: "Settings", exact: true }))
      .toBeInTheDocument();
    await expect
      .element(page.getByRole("link", { name: "Website", exact: true }))
      .toHaveAttribute("href", "/projects/p2/list");
  });
});

describe("renaming a project", () => {
  it("starts from the current name, sends RenameProject and shows the new name in the sidebar", async () => {
    const shell = seed();
    await renderApp();
    await chooseFromMenu(keel(), "Rename…");
    await expect.element(nameInput()).toHaveValue("Keel");
    await nameInput().fill("Keel core");
    await page.getByRole("button", { name: "Rename", exact: true }).click();

    await expect.poll(() => commandsOf(shell, "core_execute:rename_project").length).toBe(1);
    expect(commandsOf(shell, "core_execute:rename_project")[0]).toEqual({
      type: "rename_project",
      id: "p1",
      name: "Keel core",
    });
    await expect
      .element(page.getByRole("link", { name: "KEEL Keel core", exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
  });

  it("shows a refused name at the name, keeps the dialog, and sends again unchanged", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:rename_project",
      refuse({ kind: "validation", message: TITLE_EMPTY }),
    );
    await renderApp();
    await chooseFromMenu(keel(), "Rename…");
    await nameInput().fill("   ");
    await page.getByRole("button", { name: "Rename", exact: true }).click();

    await expect.poll(() => errorAt("Name")).toBe(TITLE_EMPTY);
    await expect.element(nameInput()).toHaveValue("   ");
    await expect.element(page.getByRole("dialog", { name: "Rename project" })).toBeInTheDocument();

    shell.state.failNext.set(
      "core_execute:rename_project",
      refuse({ kind: "validation", message: TITLE_LONG }),
    );
    await page.getByRole("button", { name: "Rename", exact: true }).click();
    await expect.poll(() => errorAt("Name")).toBe(TITLE_LONG);

    await page.getByRole("button", { name: "Rename", exact: true }).click();
    await expect.poll(() => commandsOf(shell, "core_execute:rename_project").length).toBe(3);
    await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
  });

  it("clears the refusal at the name when the name is edited", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:rename_project",
      refuse({ kind: "validation", message: TITLE_EMPTY }),
    );
    await renderApp();
    await chooseFromMenu(keel(), "Rename…");
    await nameInput().fill("   ");
    await page.getByRole("button", { name: "Rename", exact: true }).click();
    await expect.poll(() => errorAt("Name")).toBe(TITLE_EMPTY);
    await expect.element(nameInput()).toHaveAttribute("aria-invalid", "true");

    await nameInput().fill("Keel 2");
    await expect.poll(() => errorAt("Name") ?? "").toBe("");
    await expect.element(nameInput()).not.toHaveAttribute("aria-invalid", "true");
  });

  it("shows a refusal that is about no input as a message of the form", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:rename_project",
      refuse({ kind: "validation", message: "invalid: project p1 is deleted" }),
    );
    await renderApp();
    await chooseFromMenu(keel(), "Rename…");
    await page.getByRole("button", { name: "Rename", exact: true }).click();
    await expect
      .element(page.getByRole("alert"))
      .toHaveTextContent("invalid: project p1 is deleted");
    expect(errorAt("Name")).toBeNull();
  });

  it("shows a read-only workspace as a toast and keeps the dialog", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:rename_project",
      refuse({ kind: "read_only", doc_version: 9, supported: 2, message: READ_ONLY }),
    );
    await renderApp();
    await chooseFromMenu(keel(), "Rename…");
    await nameInput().fill("Keel core");
    await page.getByRole("button", { name: "Rename", exact: true }).click();
    await expect.element(page.getByText("This workspace is read-only", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText(READ_ONLY, { exact: true })).toBeInTheDocument();
    expect(errorAt("Name")).toBeNull();
    await expect.element(nameInput()).toHaveValue("Keel core");
  });
});

describe("deleting a project", () => {
  it("asks first, sends DeleteProject once confirmed, and the project leaves the sidebar after the refetch", async () => {
    const shell = seed();
    await renderApp();
    await chooseFromMenu(keel(), "Delete…");
    await expect.element(page.getByRole("alertdialog", { name: "Delete Keel?" })).toBeInTheDocument();
    expect(commandsOf(shell, "core_execute:delete_project")).toEqual([]);
    expect(listed("KEEL")).toBe(true);

    await page.getByRole("button", { name: "Delete project", exact: true }).click();
    await expect.poll(() => commandsOf(shell, "core_execute:delete_project").length).toBe(1);
    expect(commandsOf(shell, "core_execute:delete_project")[0]).toEqual({
      type: "delete_project",
      id: "p1",
    });
    await expect.element(keel()).not.toBeInTheDocument();
    await expect.element(website()).toBeInTheDocument();
    await expect.element(page.getByRole("alertdialog")).not.toBeInTheDocument();
  });

  it("sends nothing when the confirmation is cancelled", async () => {
    const shell = seed();
    await renderApp();
    await chooseFromMenu(keel(), "Delete…");
    await page.getByRole("button", { name: "Cancel", exact: true }).click();
    await expect.element(page.getByRole("alertdialog")).not.toBeInTheDocument();
    expect(commandsOf(shell, "core_execute:delete_project")).toEqual([]);
    await expect.element(keel()).toBeInTheDocument();
  });

  it("leaves the page of the project that was deleted for the start page", async () => {
    seed();
    const { router } = await renderApp("/projects/p1/list");
    await expect.element(keel()).toHaveAttribute("aria-current", "page");
    expect(window.localStorage.getItem(LAST_OPEN_KEY)).not.toBeNull();
    await chooseFromMenu(keel(), "Delete…");
    await page.getByRole("button", { name: "Delete project", exact: true }).click();

    await expect.poll(() => router.state.location.pathname).toBe("/");
    await expect.element(page.getByText("No project open", { exact: true })).toBeInTheDocument();
    await expect.element(keel()).not.toBeInTheDocument();
    expect(window.localStorage.getItem(LAST_OPEN_KEY)).toBeNull();
  });

  it("stays on the page of the open project when another one is deleted", async () => {
    seed();
    const { router } = await renderApp("/projects/p1/list");
    await chooseFromMenu(website(), "Delete…");
    await page.getByRole("button", { name: "Delete project", exact: true }).click();
    await expect.element(website()).not.toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/projects/p1/list");
  });

  it("shows a refusal in the dialog and keeps the project", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:delete_project",
      refuse({ kind: "validation", message: ALREADY_DELETED }),
    );
    await renderApp();
    await chooseFromMenu(keel(), "Delete…");
    await page.getByRole("button", { name: "Delete project", exact: true }).click();
    await expect
      .element(page.getByRole("alertdialog").getByRole("alert"))
      .toHaveTextContent(ALREADY_DELETED);
    expect(listed("KEEL")).toBe(true);

    // The next confirmation is sent.
    await page.getByRole("button", { name: "Delete project", exact: true }).click();
    await expect.element(keel()).not.toBeInTheDocument();
    expect(commandsOf(shell, "core_execute:delete_project")).toHaveLength(2);
  });

  it("shows a read-only workspace as a toast and keeps the project", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:delete_project",
      refuse({ kind: "read_only", doc_version: 9, supported: 2, message: READ_ONLY }),
    );
    await renderApp();
    await chooseFromMenu(keel(), "Delete…");
    await page.getByRole("button", { name: "Delete project", exact: true }).click();
    await expect.element(page.getByText("This workspace is read-only", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText(READ_ONLY, { exact: true })).toBeInTheDocument();
    await expect.element(page.getByRole("alertdialog", { name: "Delete Keel?" })).toBeInTheDocument();
    await page.getByRole("button", { name: "Cancel", exact: true }).click();
    await expect.element(keel()).toBeInTheDocument();
  });
});

/** Holds the command `type` until the returned function is called. */
function hold(shell: Shell, type: string): () => void {
  let release: () => void = () => {};
  shell.state.gates.set(
    `core_execute:${type}`,
    new Promise<void>((resolve) => {
      release = resolve;
    }),
  );
  return () => release();
}

describe("dismissing a project dialog while its command runs", () => {
  it("keeps the rename dialog open through Cancel, the close button and Escape until the answer, then closes", async () => {
    const shell = seed();
    const release = hold(shell, "rename_project");
    await renderApp();
    await chooseFromMenu(keel(), "Rename…");
    await nameInput().fill("Keel core");
    await page.getByRole("button", { name: "Rename", exact: true }).click();

    const dialog = page.getByRole("dialog", { name: "Rename project" });
    await expect.element(page.getByRole("button", { name: "Cancel", exact: true })).toBeDisabled();
    await expect.element(page.getByRole("button", { name: "Close", exact: true })).toBeDisabled();
    await userEvent.keyboard("{Escape}");
    await settled();
    await expect.element(dialog).toBeInTheDocument();

    release();
    await expect.element(dialog).not.toBeInTheDocument();
    await expect
      .element(page.getByRole("link", { name: "KEEL Keel core", exact: true }))
      .toBeInTheDocument();
  });

  it("lets the rename dialog be dismissed again once the command is refused", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:rename_project",
      refuse({ kind: "validation", message: TITLE_EMPTY }),
    );
    const release = hold(shell, "rename_project");
    await renderApp();
    await chooseFromMenu(keel(), "Rename…");
    await nameInput().fill("   ");
    await page.getByRole("button", { name: "Rename", exact: true }).click();
    await userEvent.keyboard("{Escape}");
    const dialog = page.getByRole("dialog", { name: "Rename project" });
    await settled();
    await expect.element(dialog).toBeInTheDocument();

    release();
    await expect.poll(() => errorAt("Name")).toBe(TITLE_EMPTY);
    await expect.element(page.getByRole("button", { name: "Cancel", exact: true })).toBeEnabled();
    await userEvent.keyboard("{Escape}");
    await expect.element(dialog).not.toBeInTheDocument();
  });

  it("keeps the delete confirmation open through Cancel and Escape until the answer, then closes", async () => {
    const shell = seed();
    const release = hold(shell, "delete_project");
    await renderApp();
    await chooseFromMenu(keel(), "Delete…");
    await page.getByRole("button", { name: "Delete project", exact: true }).click();

    const dialog = page.getByRole("alertdialog", { name: "Delete Keel?" });
    await expect.element(page.getByRole("button", { name: "Cancel", exact: true })).toBeDisabled();
    await userEvent.keyboard("{Escape}");
    await settled();
    await expect.element(dialog).toBeInTheDocument();

    release();
    await expect.element(dialog).not.toBeInTheDocument();
    await expect.element(keel()).not.toBeInTheDocument();
  });

  it("lets the delete confirmation be dismissed again once the command is refused", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:delete_project",
      refuse({ kind: "validation", message: ALREADY_DELETED }),
    );
    const release = hold(shell, "delete_project");
    await renderApp();
    await chooseFromMenu(keel(), "Delete…");
    await page.getByRole("button", { name: "Delete project", exact: true }).click();
    await userEvent.keyboard("{Escape}");
    const dialog = page.getByRole("alertdialog", { name: "Delete Keel?" });
    await settled();
    await expect.element(dialog).toBeInTheDocument();

    release();
    await expect.element(dialog.getByRole("alert")).toHaveTextContent(ALREADY_DELETED);
    await expect.element(page.getByRole("button", { name: "Cancel", exact: true })).toBeEnabled();
    await userEvent.keyboard("{Escape}");
    await expect.element(dialog).not.toBeInTheDocument();
  });
});

describe("the menus of a project in a read-only workspace", () => {
  const disabled = (name: string) =>
    expect.element(page.getByRole("menuitem", { name, exact: true })).toHaveAttribute("aria-disabled", "true");

  it("keep Project settings and disable Rename, Change key prefix and Delete, in the context menu and in the actions menu", async () => {
    const shell = seed({ readOnly: true });
    await renderApp();
    await expect.element(keel()).toBeInTheDocument();

    await keel().click({ button: "right" });
    await expect
      .element(page.getByRole("menuitem", { name: "Project settings", exact: true }))
      .not.toHaveAttribute("aria-disabled", "true");
    for (const name of ["Rename…", "Change key prefix…", "Delete…"]) await disabled(name);
    await userEvent.keyboard("{Escape}");
    await expect.element(page.getByRole("menu")).not.toBeInTheDocument();

    await page.getByRole("button", { name: "Actions for Keel", exact: true }).click();
    await expect
      .element(page.getByRole("menuitem", { name: "Project settings", exact: true }))
      .not.toHaveAttribute("aria-disabled", "true");
    for (const name of ["Rename…", "Change key prefix…", "Delete…"]) await disabled(name);
    expect(shell.callsOf("core_execute")).toHaveLength(0);
  });

  it("are enabled in a writable workspace", async () => {
    seed();
    await renderApp();
    await expect.element(keel()).toBeInTheDocument();
    await keel().click({ button: "right" });
    for (const name of ["Rename…", "Change key prefix…", "Delete…"]) {
      await expect
        .element(page.getByRole("menuitem", { name, exact: true }))
        .not.toHaveAttribute("aria-disabled", "true");
    }
  });
});
