// The menu, the dialogs and their backdrops are sized by the stylesheet; without it an inert
// backdrop can cover the page. With it the sidebar is hidden below the `md` breakpoint, so the
// tests run in a viewport above it.
import "@/styles/globals.css";
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node, refuse } from "@/test/mock-core";

type Shell = ReturnType<typeof installMockCore>;

const TAKEN = "invalid: the key prefix WEB is already used by a project";
const NOT_A_KEY = 'invalid: not a project key (2 to 10 uppercase ASCII letters): "K"';
const READ_ONLY =
  "the document has schema version 9; this Keel supports up to 2 and opens it read-only";

function seed(): Shell {
  const shell = installMockCore();
  shell.state.projects.push(
    node("p1", "project", "KEEL", "Keel"),
    node("p2", "project", "WEB", "Website"),
  );
  return shell;
}

const keel = () => page.getByRole("link", { name: "KEEL Keel", exact: true });
const keyInput = () => page.getByRole("textbox", { name: "Key prefix", exact: true });
const confirm = () => page.getByRole("button", { name: "Change key prefix", exact: true });

async function openFromMenu() {
  await expect.element(keel()).toBeInTheDocument();
  await keel().click({ button: "right" });
  await page.getByRole("menuitem", { name: "Change key prefix…", exact: true }).click();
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

describe("the key prefix dialog, opened from the project menu of a project without a marker", () => {
  it("starts from the current prefix and says that keys change, old keys work and Ctrl+Z does not undo it", async () => {
    seed();
    await renderApp();
    await openFromMenu();
    const dialog = page.getByRole("dialog", { name: "Change key prefix" });
    await expect.element(dialog).toBeInTheDocument();
    await expect.element(keyInput()).toHaveValue("KEEL");
    const text = dialog.element().textContent ?? "";
    expect(text).toContain("old keys still find their items");
    expect(text).toContain("this cannot be undone with Ctrl+Z");
  });

  it("is drawn to the guide: a 10 px popup, a Title-size title, a 32 px input with an 8 px radius, the actions last on the right", async () => {
    seed();
    await renderApp();
    await openFromMenu();
    const dialog = page.getByRole("dialog", { name: "Change key prefix" });
    await expect.element(dialog).toBeInTheDocument();
    const popup = dialog.element();
    expect(getComputedStyle(popup).borderTopLeftRadius).toBe("10px");
    expect(getComputedStyle(popup.querySelector("[data-slot=dialog-title]") as Element).fontSize).toBe("15px");
    const control = popup.querySelector("[data-slot=input-control]") as HTMLElement;
    expect(control.getBoundingClientRect().height).toBe(32);
    expect(getComputedStyle(control).borderTopLeftRadius).toBe("8px");
    const buttons = [...popup.querySelectorAll("[data-slot=dialog-footer] button")].map(
      (button) => button.textContent,
    );
    expect(buttons).toEqual(["Cancel", "Change key prefix"]);
    const footer = popup.querySelector("[data-slot=dialog-footer]") as HTMLElement;
    expect(getComputedStyle(footer).justifyContent).toMatch(/^(flex|flow)-end$/);
  });

  it("sends SetProjectKeyPrefix with the typed prefix, and the sidebar shows the new prefix after the refetch", async () => {
    const shell = seed();
    await renderApp();
    await openFromMenu();
    await keyInput().fill("core");
    await confirm().click();

    await expect.poll(() => commandsOf(shell, "core_execute:set_project_key_prefix").length).toBe(1);
    expect(commandsOf(shell, "core_execute:set_project_key_prefix")[0]).toEqual({
      type: "set_project_key_prefix",
      project: "p1",
      key_prefix: "core",
    });
    await expect.element(page.getByRole("link", { name: "CORE Keel", exact: true })).toBeInTheDocument();
    await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
  });

  it("shows a taken prefix at the field, keeps the dialog, and sends again once it is changed", async () => {
    const shell = seed();
    await renderApp();
    await openFromMenu();
    await keyInput().fill("web");
    await confirm().click();

    await expect.poll(() => errorAt("Key prefix")).toBe(TAKEN);
    await expect.element(page.getByRole("dialog", { name: "Change key prefix" })).toBeInTheDocument();
    await expect.element(keyInput()).toHaveValue("web");

    await keyInput().fill("core");
    await confirm().click();
    await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
    await expect.element(page.getByRole("link", { name: "CORE Keel", exact: true })).toBeInTheDocument();
    expect(commandsOf(shell, "core_execute:set_project_key_prefix")).toHaveLength(2);
  });

  it("clears the refusal at the field when the prefix is edited", async () => {
    seed();
    await renderApp();
    await openFromMenu();
    await keyInput().fill("web");
    await confirm().click();
    await expect.poll(() => errorAt("Key prefix")).toBe(TAKEN);
    await expect.element(keyInput()).toHaveAttribute("aria-invalid", "true");

    await keyInput().fill("webs");
    await expect.poll(() => errorAt("Key prefix") ?? "").toBe("");
    await expect.element(keyInput()).not.toHaveAttribute("aria-invalid", "true");
  });

  it("shows a prefix that is not 2 to 10 letters at the field", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:set_project_key_prefix",
      refuse({ kind: "validation", message: NOT_A_KEY }),
    );
    await renderApp();
    await openFromMenu();
    await keyInput().fill("k");
    await confirm().click();
    await expect.poll(() => errorAt("Key prefix")).toBe(NOT_A_KEY);
  });

  it("shows a refusal that is about no input as a message of the form", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:set_project_key_prefix",
      refuse({ kind: "validation", message: "invalid: project p1 is deleted" }),
    );
    await renderApp();
    await openFromMenu();
    await confirm().click();
    await expect
      .element(page.getByRole("dialog").getByRole("alert"))
      .toHaveTextContent("invalid: project p1 is deleted");
    expect(errorAt("Key prefix")).toBeNull();
  });

  it("shows a read-only workspace as a toast and keeps the dialog", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:set_project_key_prefix",
      refuse({ kind: "read_only", doc_version: 9, supported: 2, message: READ_ONLY }),
    );
    await renderApp();
    await openFromMenu();
    await keyInput().fill("core");
    await confirm().click();
    await expect.element(page.getByText("This workspace is read-only", { exact: true })).toBeInTheDocument();
    expect(errorAt("Key prefix")).toBeNull();
    await expect.element(keyInput()).toHaveValue("core");
  });
});

describe("dismissing the key prefix dialog while the command runs", () => {
  /** Holds the command until `release` is called. */
  function hold(shell: Shell) {
    let release: () => void = () => {};
    shell.state.gates.set(
      "core_execute:set_project_key_prefix",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    return () => release();
  }

  it("ignores Cancel, the close button and Escape until the command is answered, then closes", async () => {
    const shell = seed();
    const release = hold(shell);
    await renderApp();
    await openFromMenu();
    await keyInput().fill("core");
    await confirm().click();

    const dialog = page.getByRole("dialog", { name: "Change key prefix" });
    await expect.element(page.getByRole("button", { name: "Cancel", exact: true })).toBeDisabled();
    await expect.element(page.getByRole("button", { name: "Close", exact: true })).toBeDisabled();
    await userEvent.keyboard("{Escape}");
    await settled();
    await expect.element(dialog).toBeInTheDocument();

    release();
    await expect.element(dialog).not.toBeInTheDocument();
    expect(commandsOf(shell, "core_execute:set_project_key_prefix")).toHaveLength(1);
  });

  it("can be dismissed again once the command is refused", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:set_project_key_prefix",
      refuse({ kind: "validation", message: TAKEN }),
    );
    const release = hold(shell);
    await renderApp();
    await openFromMenu();
    await keyInput().fill("web");
    await confirm().click();
    await userEvent.keyboard("{Escape}");
    const dialog = page.getByRole("dialog", { name: "Change key prefix" });
    await settled();
    await expect.element(dialog).toBeInTheDocument();

    release();
    await expect.poll(() => errorAt("Key prefix")).toBe(TAKEN);
    await expect.element(page.getByRole("button", { name: "Cancel", exact: true })).toBeEnabled();
    await userEvent.keyboard("{Escape}");
    await expect.element(dialog).not.toBeInTheDocument();
  });
});
