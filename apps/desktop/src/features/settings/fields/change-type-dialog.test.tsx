import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { field, installMockCore, node, refuse } from "@/test/mock-core";
// The popups of Base UI have no size rules without the stylesheet.
import "@/styles/globals.css";

type Shell = ReturnType<typeof installMockCore>;

/** A shell with the project `p1` and two fields: `f1`, a text field, and `f2`, a number field. */
function seed(): Shell {
  const shell = installMockCore();
  shell.state.projects.push(node("p1", "project", "KEEL", "Keel"));
  shell.state.fields.push(field("f1", "Notes", "text"), field("f2", "Estimate", "number"));
  return shell;
}

/** The command of the last `core_execute` of `type`. */
function lastCommand(shell: Shell, type: string): unknown {
  const call = shell.callsOf(`core_execute:${type}`).at(-1);
  return (call?.payload as { command: unknown } | undefined)?.command;
}

async function openDialog() {
  await page.getByRole("button", { name: "Change type…", exact: true }).click();
  await expect.element(page.getByRole("dialog")).toBeInTheDocument();
}

async function chooseType(option: string) {
  await page.getByRole("combobox", { name: "New type", exact: true }).click();
  await page.getByRole("option", { name: option, exact: true }).click();
}

const confirm = () => page.getByRole("button", { name: "Change type", exact: true });

beforeEach(() => {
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

describe("the change type dialog", () => {
  it("sends ChangeFieldType with the field and the new type once confirmed", async () => {
    const shell = seed();
    await renderApp("/settings/fields/f2");
    await openDialog();
    expect(shell.callsOf("core_execute:change_field_type")).toHaveLength(0);

    await chooseType("Text");
    await confirm().click();

    await expect.element(page.getByText("Type changed to Text", { exact: true })).toBeInTheDocument();
    expect(shell.callsOf("core_execute:change_field_type")).toHaveLength(1);
    expect(lastCommand(shell, "change_field_type")).toEqual({
      type: "change_field_type",
      field: "f2",
      new_type: "text",
    });
  });

  it("cannot be confirmed with the current type", async () => {
    const shell = seed();
    await renderApp("/settings/fields/f2");
    await openDialog();
    await expect
      .element(page.getByRole("combobox", { name: "New type", exact: true }))
      .toHaveTextContent("Number (current)");
    await expect.element(confirm()).toBeDisabled();

    await chooseType("Date");
    await expect.element(confirm()).toBeEnabled();
    await chooseType("Number (current)");
    await expect.element(confirm()).toBeDisabled();
    expect(shell.callsOf("core_execute:change_field_type")).toHaveLength(0);
  });

  it("states that the change cannot be undone with Ctrl+Z", async () => {
    seed();
    await renderApp("/settings/fields/f2");
    await openDialog();
    await expect
      .element(page.getByRole("dialog").getByText(/this cannot be undone with Ctrl\+Z\./))
      .toBeInTheDocument();
    await expect
      .element(page.getByRole("dialog").getByText(/converted when the new type has a counterpart/))
      .toBeInTheDocument();
  });

  it("shows a pending confirm button while the command runs", async () => {
    const shell = seed();
    let release = () => {};
    shell.state.gates.set(
      "core_execute:change_field_type",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderApp("/settings/fields/f2");
    await openDialog();
    await chooseType("Text");
    await confirm().click();

    const pending = page.getByRole("button", { name: /^Change type/ });
    await expect.element(pending).toHaveAttribute("data-loading");
    await expect.element(pending).toBeDisabled();
    await expect.element(pending.getByRole("status", { name: "Loading" })).toBeInTheDocument();
    expect(shell.callsOf("core_execute:change_field_type")).toHaveLength(1);

    release();
    await expect.element(page.getByText("Type changed to Text", { exact: true })).toBeInTheDocument();
  });

  it("cannot be dismissed while the command runs, and shows what was cleared once it is answered", async () => {
    const shell = seed();
    shell.state.items.push(node("i1", "task", "KEEL-1", "Fix the crash"));
    shell.state.droppedValues = [{ item: "i1", field: "f2", reason: "not_convertible" }];
    let release = () => {};
    shell.state.gates.set(
      "core_execute:change_field_type",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderApp("/settings/fields/f2");
    await openDialog();
    await chooseType("Text");
    await confirm().click();

    await expect.element(page.getByRole("button", { name: "Cancel", exact: true })).toBeDisabled();
    await expect.element(page.getByRole("button", { name: "Close", exact: true })).toBeDisabled();
    await userEvent.keyboard("{Escape}");
    await new Promise((resolve) => setTimeout(resolve, 400));
    await expect.element(page.getByRole("dialog")).toBeInTheDocument();

    release();
    await expect.element(page.getByText("Type changed to Text", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText(/1 value was cleared/)).toBeInTheDocument();
    await expect
      .element(page.getByRole("link", { name: "KEEL-1 Fix the crash" }))
      .toBeInTheDocument();
  });

  it("can be dismissed again once the change is refused", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:change_field_type",
      refuse({ kind: "validation", message: "invalid: field f2 is deleted" }),
    );
    let release = () => {};
    shell.state.gates.set(
      "core_execute:change_field_type",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderApp("/settings/fields/f2");
    await openDialog();
    await chooseType("Text");
    await confirm().click();
    await userEvent.keyboard("{Escape}");
    await new Promise((resolve) => setTimeout(resolve, 400));
    await expect.element(page.getByRole("dialog")).toBeInTheDocument();

    release();
    await expect
      .element(page.getByRole("dialog").getByText("invalid: field f2 is deleted", { exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Cancel", exact: true })).toBeEnabled();
    await userEvent.keyboard("{Escape}");
    await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
  });

  it("shows a success message when the change cleared no value, and the field has the new type", async () => {
    const shell = seed();
    shell.state.droppedValues = [];
    await renderApp("/settings/fields/f2");
    await expect
      .element(page.getByRole("heading", { level: 1 }).getByText("Estimate", { exact: true }))
      .toBeInTheDocument();
    await openDialog();
    await chooseType("Text");
    await confirm().click();

    await expect
      .element(page.getByText(/no value was cleared/))
      .toBeInTheDocument();
    expect(page.getByRole("region", { name: "Cleared values" }).elements()).toHaveLength(0);
    await page.getByRole("dialog").getByText("Close", { exact: true }).click();
    await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
    await expect
      .element(page.getByRole("main").getByText("Text", { exact: true }))
      .toBeInTheDocument();
  });

  it("shows the core's refusal in the dialog, keeps the type and lets the change be sent again", async () => {
    const shell = seed();
    const message = "invalid: field f2 is deleted";
    shell.state.failNext.set(
      "core_execute:change_field_type",
      refuse({ kind: "validation", message }),
    );
    await renderApp("/settings/fields/f2");
    await openDialog();
    await chooseType("Text");
    await confirm().click();

    await expect.element(page.getByRole("dialog").getByText(message, { exact: true })).toBeInTheDocument();
    await expect
      .element(page.getByRole("combobox", { name: "New type", exact: true }))
      .toHaveAttribute("aria-invalid", "true");
    expect(shell.state.fields.find((candidate) => candidate.id === "f2")?.field_type).toBe("number");

    await confirm().click();
    await expect.element(page.getByText("Type changed to Text", { exact: true })).toBeInTheDocument();
    expect(shell.callsOf("core_execute:change_field_type")).toHaveLength(2);
    expect(shell.state.fields.find((candidate) => candidate.id === "f2")?.field_type).toBe("text");
  });

  it("shows a failed command in the dialog and does not report a change", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:change_field_type",
      refuse({ kind: "storage", message: "The disk is gone." }),
    );
    await renderApp("/settings/fields/f2");
    await openDialog();
    await chooseType("Text");
    await confirm().click();

    await expect.element(page.getByRole("dialog").getByText("The disk is gone.", { exact: true })).toBeInTheDocument();
    expect(page.getByText(/Type changed to/).elements()).toHaveLength(0);
    expect(shell.state.fields.find((candidate) => candidate.id === "f2")?.field_type).toBe("number");
    await expect.element(confirm()).toBeEnabled();
  });
});
