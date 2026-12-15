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

/**
 * A shell with the project `p1` and three fields: `f1`, a single select with three options, `f2`,
 * a number field, and `f3`, a deleted text field.
 */
function seed(options: { readOnly?: boolean } = {}): Shell {
  const shell = installMockCore(options);
  shell.state.projects.push(node("p1", "project", "KEEL", "Keel"));
  const deleted = field("f3", "Customer", "text");
  deleted.tombstone = { deleted_at: 0, deleted_by: "u" };
  shell.state.fields.push(
    field("f1", "Severity", "single_select", ["Low", "Medium", "High"]),
    field("f2", "Estimate", "number"),
    deleted,
  );
  return shell;
}

/** The command of the last `core_execute` of `type`. */
function lastCommand(shell: Shell, type: string): unknown {
  const call = shell.callsOf(`core_execute:${type}`).at(-1);
  return (call?.payload as { command: unknown } | undefined)?.command;
}

/** The names of the options on the field page, in the order shown. */
function optionNames(): string[] {
  const section = page.getByRole("region", { name: "Options", exact: true }).element();
  return [...section.querySelectorAll("[data-slot=settings-row]")].map(
    (row) => row.textContent?.trim() ?? "",
  );
}

/** The row of a list section (`Fields` or `Deleted fields`) that shows `text`. */
function rowIn(section: string, text: string) {
  return page
    .getByRole("region", { name: section, exact: true })
    .getByRole("listitem")
    .filter({ hasText: text });
}

/** Opens the "…" menu of the row called `name` and chooses `item`. */
async function chooseAction(name: string, item: string) {
  await page.getByRole("button", { name: `${name} actions`, exact: true }).click();
  await page.getByRole("menuitem", { name: item, exact: true }).click();
}

const TAKEN_SEVERITY =
  'invalid: another live field is already named "Severity" (names compare case-insensitively)';
const TAKEN_ESTIMATE =
  'invalid: another live field is already named "Estimate" (names compare case-insensitively)';

async function choose(trigger: string, option: string) {
  await page.getByRole("combobox", { name: trigger, exact: true }).click();
  await page.getByRole("option", { name: option, exact: true }).click();
}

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

describe("the field list", () => {
  it("lists the live fields with their type and options, and the deleted ones apart", async () => {
    seed();
    await renderApp("/settings/fields");
    const severity = rowIn("Fields", "Severity");
    await expect.element(severity.getByText("Single select", { exact: true })).toBeInTheDocument();
    await expect.element(severity.getByText("Low, Medium, High", { exact: true })).toBeInTheDocument();
    await expect
      .element(rowIn("Fields", "Estimate").getByText("Number", { exact: true }))
      .toBeInTheDocument();

    await expect
      .element(page.getByRole("heading", { level: 2, name: "Deleted fields", exact: true }))
      .toBeInTheDocument();
    const deleted = page.getByRole("region", { name: "Deleted fields" });
    await expect.element(deleted.getByText("Customer", { exact: true })).toBeInTheDocument();
    expect(rowIn("Fields", "Customer").elements()).toHaveLength(0);
    expect(page.getByRole("link", { name: "Customer", exact: true }).elements()).toHaveLength(0);
  });

  it("is a list of rows with the type and Required as text and no badge, and no table", async () => {
    const shell = seed();
    shell.state.fields[1]!.required = true;
    await renderApp("/settings/fields");
    await expect.element(page.getByRole("link", { name: "Severity", exact: true })).toBeInTheDocument();
    expect(document.querySelector("table")).toBeNull();
    const estimate = rowIn("Fields", "Estimate");
    await expect.element(estimate.getByText("Required", { exact: true })).toBeInTheDocument();
    for (const row of [rowIn("Fields", "Severity"), estimate]) {
      expect(row.element().querySelectorAll("[data-slot=badge]")).toHaveLength(0);
    }
    expect(document.querySelectorAll("h1")).toHaveLength(1);
  });

  it("opens the rename, change type and delete dialogs from the menu of a row", async () => {
    const shell = seed();
    await renderApp("/settings/fields");
    await expect.element(page.getByRole("link", { name: "Estimate", exact: true })).toBeInTheDocument();

    await chooseAction("Estimate", "Rename…");
    await page.getByRole("textbox", { name: "Field name", exact: true }).fill("Effort");
    await page.getByRole("button", { name: "Rename", exact: true }).click();
    await expect.element(page.getByRole("link", { name: "Effort", exact: true })).toBeInTheDocument();
    expect(lastCommand(shell, "rename_field")).toEqual({
      type: "rename_field",
      field: "f2",
      name: "Effort",
    });

    await chooseAction("Effort", "Change type…");
    await expect.element(page.getByRole("dialog", { name: 'Change type of "Effort"' })).toBeInTheDocument();
    await page.getByRole("button", { name: "Cancel", exact: true }).click();
    expect(shell.callsOf("core_execute:change_field_type")).toHaveLength(0);

    await chooseAction("Effort", "Delete field");
    await expect.element(page.getByText('Delete field "Effort"?', { exact: true })).toBeInTheDocument();
    expect(shell.callsOf("core_execute:delete_field")).toHaveLength(0);
    await page.getByRole("alertdialog").getByRole("button", { name: "Delete field", exact: true }).click();
    await expect
      .element(page.getByRole("region", { name: "Deleted fields" }).getByText("Effort", { exact: true }))
      .toBeInTheDocument();
    expect(lastCommand(shell, "delete_field")).toEqual({ type: "delete_field", field: "f2" });
  });

  it("shows no deleted section when no field is deleted", async () => {
    const shell = seed();
    shell.state.fields.pop();
    await renderApp("/settings/fields");
    await expect.element(page.getByRole("link", { name: "Severity", exact: true })).toBeInTheDocument();
    expect(page.getByText("Deleted fields", { exact: true }).elements()).toHaveLength(0);
  });

  it("shows a skeleton while the fields load", async () => {
    const shell = seed();
    let release = () => {};
    shell.state.gates.set(
      "core_query:list_fields",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderApp("/settings/fields");
    await expect.element(page.getByRole("status", { name: "Loading fields" })).toBeInTheDocument();
    release();
    await expect.element(page.getByRole("link", { name: "Severity", exact: true })).toBeInTheDocument();
    expect(page.getByRole("status", { name: "Loading fields" }).elements()).toHaveLength(0);
  });

  it("says when there is no custom field yet, with the create action", async () => {
    const shell = installMockCore();
    await renderApp("/settings/fields");
    await expect.element(page.getByText("No custom fields yet", { exact: true })).toBeInTheDocument();
    await page.getByRole("button", { name: "Create a field", exact: true }).click();
    await page.getByRole("textbox", { name: "Field name", exact: true }).fill("Customer");
    await page.getByRole("button", { name: "Create field", exact: true }).click();
    await expect.element(page.getByRole("link", { name: "Customer", exact: true })).toBeInTheDocument();
    expect(page.getByText("No custom fields yet", { exact: true }).elements()).toHaveLength(0);
    expect(shell.callsOf("core_execute:create_field")).toHaveLength(1);
  });

  it("shows the error with a retry, never an empty list", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_query:list_fields",
      refuse({ kind: "storage", message: "the index is unreadable" }),
    );
    await renderApp("/settings/fields");
    await expect
      .element(page.getByText("The fields could not be loaded", { exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByText("the index is unreadable", { exact: true })).toBeInTheDocument();
    expect(page.getByText("No custom fields yet", { exact: true }).elements()).toHaveLength(0);

    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(page.getByRole("link", { name: "Severity", exact: true })).toBeInTheDocument();
  });

  it("creates a field of a plain type and shows it after the refetch", async () => {
    const shell = seed();
    await renderApp("/settings/fields");
    await page.getByRole("button", { name: "New field", exact: true }).click();
    const create = page.getByRole("button", { name: "Create field", exact: true });
    await expect.element(create).toBeDisabled();
    await page.getByRole("textbox", { name: "Field name", exact: true }).fill("  Due by  ");
    await choose("Field type", "Date");
    expect(page.getByRole("textbox", { name: "Option 1 name" }).elements()).toHaveLength(0);
    await create.click();

    await expect.element(page.getByRole("link", { name: "Due by", exact: true })).toBeInTheDocument();
    expect(lastCommand(shell, "create_field")).toEqual({
      type: "create_field",
      name: "Due by",
      field_type: "date",
      options: [],
    });
  });

  it("creates a select field with its options, in the order entered", async () => {
    const shell = seed();
    await renderApp("/settings/fields");
    await page.getByRole("button", { name: "New field", exact: true }).click();
    await page.getByRole("textbox", { name: "Field name", exact: true }).fill("Team");
    await choose("Field type", "Multi select");
    await page.getByRole("textbox", { name: "Option 1 name", exact: true }).fill("Backend");
    await page.getByRole("textbox", { name: "Option 2 name", exact: true }).fill("Frontend");
    await page.getByRole("button", { name: "Add option", exact: true }).click();
    await page.getByRole("textbox", { name: "Option 3 name", exact: true }).fill("Design");
    await page.getByRole("button", { name: "Remove option 2", exact: true }).click();
    await page.getByRole("button", { name: "Create field", exact: true }).click();

    await expect.element(page.getByRole("link", { name: "Team", exact: true })).toBeInTheDocument();
    expect(lastCommand(shell, "create_field")).toEqual({
      type: "create_field",
      name: "Team",
      field_type: "multi_select",
      options: ["Backend", "Design"],
    });
    await expect
      .element(rowIn("Fields", "Team").getByText("Backend, Design", { exact: true }))
      .toBeInTheDocument();
  });

  it("shows a duplicate name at the name of the create dialog", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:create_field",
      refuse({
        kind: "validation",
        message: 'invalid: another live field is already named "Severity" (names compare case-insensitively)',
      }),
    );
    await renderApp("/settings/fields");
    await page.getByRole("button", { name: "New field", exact: true }).click();
    await page.getByRole("textbox", { name: "Field name", exact: true }).fill("Severity");
    await page.getByRole("button", { name: "Create field", exact: true }).click();

    const message = page.getByText(
      'invalid: another live field is already named "Severity" (names compare case-insensitively)',
    );
    await expect.element(message).toBeInTheDocument();
    expect(page.getByRole("group", { name: "Options" }).elements()).toHaveLength(0);
    await expect.element(page.getByRole("dialog")).toBeInTheDocument();
  });

  it("sends the create again after a refusal once the name is changed", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:create_field",
      refuse({ kind: "validation", message: TAKEN_SEVERITY }),
    );
    await renderApp("/settings/fields");
    await page.getByRole("button", { name: "New field", exact: true }).click();
    const name = page.getByRole("textbox", { name: "Field name", exact: true });
    await name.fill("Severity");
    await page.getByRole("button", { name: "Create field", exact: true }).click();
    await expect.element(page.getByText(TAKEN_SEVERITY)).toBeInTheDocument();
    await expect.element(name).toHaveAttribute("aria-invalid", "true");
    await expect.element(name).toHaveAccessibleDescription(TAKEN_SEVERITY);

    await name.fill("Urgency");
    await page.getByRole("button", { name: "Create field", exact: true }).click();
    await expect.poll(() => shell.callsOf("core_execute:create_field")).toHaveLength(2);
    expect(lastCommand(shell, "create_field")).toMatchObject({ name: "Urgency" });
    await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
  });

  it("sends the create again for the same name and shows the refusal again", async () => {
    const shell = seed();
    const refusal = refuse({ kind: "validation", message: TAKEN_SEVERITY });
    shell.state.failNext.set("core_execute:create_field", refusal);
    await renderApp("/settings/fields");
    await page.getByRole("button", { name: "New field", exact: true }).click();
    const name = page.getByRole("textbox", { name: "Field name", exact: true });
    await name.fill("Severity");
    await page.getByRole("button", { name: "Create field", exact: true }).click();
    await expect.element(page.getByText(TAKEN_SEVERITY)).toBeInTheDocument();

    shell.state.failNext.set("core_execute:create_field", refusal);
    await page.getByRole("button", { name: "Create field", exact: true }).click();
    await expect.poll(() => shell.callsOf("core_execute:create_field")).toHaveLength(2);
    await expect.element(page.getByText(TAKEN_SEVERITY)).toBeInTheDocument();
    await expect.element(name).toHaveAttribute("aria-invalid", "true");
  });

  it("shows EmptyOptionName at the options of the create dialog", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:create_field",
      refuse({ kind: "validation", message: "invalid: an option name is empty" }),
    );
    await renderApp("/settings/fields");
    await page.getByRole("button", { name: "New field", exact: true }).click();
    await page.getByRole("textbox", { name: "Field name", exact: true }).fill("Team");
    await choose("Field type", "Single select");
    await page.getByRole("button", { name: "Create field", exact: true }).click();

    await expect
      .element(page.getByRole("group", { name: "Options" }).getByText("invalid: an option name is empty", { exact: true }))
      .toBeInTheDocument();
  });

  it("clears the refusal at the name, and at the options, of the create dialog when what it is about is edited", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:create_field",
      refuse({ kind: "validation", message: TAKEN_SEVERITY }),
    );
    await renderApp("/settings/fields");
    await page.getByRole("button", { name: "New field", exact: true }).click();
    const name = page.getByRole("textbox", { name: "Field name", exact: true });
    await name.fill("Severity");
    await page.getByRole("button", { name: "Create field", exact: true }).click();
    await expect.element(page.getByText(TAKEN_SEVERITY)).toBeInTheDocument();
    await expect.element(name).toHaveAttribute("aria-invalid", "true");

    await name.fill("Urgency");
    expect(page.getByText(TAKEN_SEVERITY).elements()).toHaveLength(0);
    await expect.element(name).not.toHaveAttribute("aria-invalid", "true");

    await choose("Field type", "Single select");
    shell.state.failNext.set(
      "core_execute:create_field",
      refuse({ kind: "validation", message: "invalid: an option name is empty" }),
    );
    await page.getByRole("button", { name: "Create field", exact: true }).click();
    const options = page.getByRole("group", { name: "Options" });
    await expect.element(options.getByText("invalid: an option name is empty", { exact: true })).toBeInTheDocument();

    // Editing the name leaves the refusal about the options; editing an option clears it.
    await name.fill("Urgency 2");
    await expect.element(options.getByText("invalid: an option name is empty", { exact: true })).toBeInTheDocument();
    await page.getByRole("textbox", { name: "Option 1 name", exact: true }).fill("Low");
    expect(options.getByText("invalid: an option name is empty", { exact: true }).elements()).toHaveLength(0);
  });

  it("restores a deleted field, which moves to the live list", async () => {
    const shell = seed();
    await renderApp("/settings/fields");
    await page.getByRole("button", { name: "Restore Customer", exact: true }).click();

    await expect.element(page.getByRole("link", { name: "Customer", exact: true })).toBeInTheDocument();
    expect(lastCommand(shell, "restore_field")).toEqual({ type: "restore_field", field: "f3" });
    expect(page.getByText("Deleted fields", { exact: true }).elements()).toHaveLength(0);
  });

  it("shows the refusal of a restore while the name is taken, at the deleted field", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:restore_field",
      refuse({
        kind: "validation",
        message: 'invalid: another live field is already named "Customer" (names compare case-insensitively)',
      }),
    );
    await renderApp("/settings/fields");
    await page.getByRole("button", { name: "Restore Customer", exact: true }).click();

    await expect
      .element(
        page
          .getByRole("region", { name: "Deleted fields" })
          .getByText('invalid: another live field is already named "Customer" (names compare case-insensitively)'),
      )
      .toBeInTheDocument();
    expect(page.getByRole("link", { name: "Customer", exact: true }).elements()).toHaveLength(0);
  });
});

describe("the field page", () => {
  it("shows the field, its type and its options in order", async () => {
    seed();
    await renderApp("/settings/fields/f1");
    await expect
      .element(page.getByRole("heading", { level: 1, name: "Severity", exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByText("Single select", { exact: true })).toBeInTheDocument();
    await expect.poll(optionNames).toEqual(["Low", "Medium", "High"]);
    expect(document.querySelector("table")).toBeNull();
    expect(document.querySelectorAll("h1")).toHaveLength(1);
  });

  it("says when a select field has no options yet, with the way to add one", async () => {
    const shell = seed();
    shell.state.fields.push(field("f4", "Team", "multi_select"));
    await renderApp("/settings/fields/f4");
    await expect.element(page.getByText("No options yet", { exact: true })).toBeInTheDocument();
    await page.getByRole("textbox", { name: "New option name", exact: true }).fill("Backend");
    await page.getByRole("button", { name: "Add option", exact: true }).click();
    await expect.poll(optionNames).toEqual(["Backend"]);
    expect(page.getByText("No options yet", { exact: true }).elements()).toHaveLength(0);
  });

  it("has no options section for a field without options", async () => {
    seed();
    await renderApp("/settings/fields/f2");
    await expect
      .element(page.getByRole("heading", { level: 1, name: "Estimate", exact: true }))
      .toBeInTheDocument();
    expect(page.getByRole("heading", { name: "Options", exact: true }).elements()).toHaveLength(0);
  });

  it("says when the field does not exist or is deleted", async () => {
    seed();
    await renderApp("/settings/fields/f3");
    await expect.element(page.getByText("Field not found", { exact: true })).toBeInTheDocument();
  });

  it("shows a skeleton while the field loads", async () => {
    const shell = seed();
    let release = () => {};
    shell.state.gates.set(
      "core_query:list_fields",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderApp("/settings/fields/f1");
    await expect.element(page.getByRole("status", { name: "Loading the field" })).toBeInTheDocument();
    release();
    await expect
      .element(page.getByRole("heading", { level: 1, name: "Severity", exact: true }))
      .toBeInTheDocument();
  });

  it("shows the error with a retry, never a missing field", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_query:list_fields",
      refuse({ kind: "storage", message: "the index is unreadable" }),
    );
    await renderApp("/settings/fields/f1");
    await expect
      .element(page.getByText("The field could not be loaded", { exact: true }))
      .toBeInTheDocument();
    expect(page.getByText("Field not found", { exact: true }).elements()).toHaveLength(0);

    await page.getByRole("button", { name: "Try again" }).click();
    await expect
      .element(page.getByRole("heading", { level: 1, name: "Severity", exact: true }))
      .toBeInTheDocument();
  });

  it("renames the field", async () => {
    const shell = seed();
    await renderApp("/settings/fields/f1");
    await page.getByRole("button", { name: "Rename field", exact: true }).click();
    const name = page.getByRole("textbox", { name: "Field name", exact: true });
    await expect.element(name).toHaveValue("Severity");
    await name.fill("Impact");
    await page.getByRole("button", { name: "Rename", exact: true }).click();

    await expect
      .element(page.getByRole("heading", { level: 1, name: "Impact", exact: true }))
      .toBeInTheDocument();
    expect(lastCommand(shell, "rename_field")).toEqual({
      type: "rename_field",
      field: "f1",
      name: "Impact",
    });
  });

  it("does not take typing in the field name while the rename runs", async () => {
    const shell = seed();
    let release = () => {};
    shell.state.gates.set(
      "core_execute:rename_field",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderApp("/settings/fields/f1");
    await page.getByRole("button", { name: "Rename field", exact: true }).click();
    const name = page.getByRole("textbox", { name: "Field name", exact: true });
    await name.fill("Impact");
    await page.getByRole("button", { name: "Rename", exact: true }).click();
    await expect.element(name).toHaveAttribute("readonly");
    await userEvent.keyboard("XYZ");
    await expect.element(name).toHaveValue("Impact");

    release();
    await expect
      .element(page.getByRole("heading", { level: 1, name: "Impact", exact: true }))
      .toBeInTheDocument();
    expect(lastCommand(shell, "rename_field")).toMatchObject({ name: "Impact" });
  });

  it("shows a duplicate name at the name of the rename dialog", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:rename_field",
      refuse({
        kind: "validation",
        message: 'invalid: another live field is already named "Estimate" (names compare case-insensitively)',
      }),
    );
    await renderApp("/settings/fields/f1");
    await page.getByRole("button", { name: "Rename field", exact: true }).click();
    await page.getByRole("textbox", { name: "Field name", exact: true }).fill("Estimate");
    await page.getByRole("button", { name: "Rename", exact: true }).click();

    await expect
      .element(
        page
          .getByRole("dialog")
          .getByText('invalid: another live field is already named "Estimate" (names compare case-insensitively)'),
      )
      .toBeInTheDocument();
    expect(lastCommand(shell, "rename_field")).toEqual({
      type: "rename_field",
      field: "f1",
      name: "Estimate",
    });
  });

  it("sends the rename again after a refusal once the name is changed", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:rename_field",
      refuse({ kind: "validation", message: TAKEN_ESTIMATE }),
    );
    await renderApp("/settings/fields/f1");
    await page.getByRole("button", { name: "Rename field", exact: true }).click();
    const name = page.getByRole("textbox", { name: "Field name", exact: true });
    await name.fill("Estimate");
    await page.getByRole("button", { name: "Rename", exact: true }).click();
    await expect.element(page.getByRole("dialog").getByText(TAKEN_ESTIMATE)).toBeInTheDocument();
    await expect.element(name).toHaveAttribute("aria-invalid", "true");
    await expect.element(name).toHaveAccessibleDescription(TAKEN_ESTIMATE);

    await name.fill("Impact");
    await page.getByRole("button", { name: "Rename", exact: true }).click();
    await expect.poll(() => shell.callsOf("core_execute:rename_field")).toHaveLength(2);
    expect(lastCommand(shell, "rename_field")).toEqual({
      type: "rename_field",
      field: "f1",
      name: "Impact",
    });
    await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
  });

  it("sends the rename again for the same name and shows the refusal again", async () => {
    const shell = seed();
    const refusal = refuse({ kind: "validation", message: TAKEN_ESTIMATE });
    shell.state.failNext.set("core_execute:rename_field", refusal);
    await renderApp("/settings/fields/f1");
    await page.getByRole("button", { name: "Rename field", exact: true }).click();
    const name = page.getByRole("textbox", { name: "Field name", exact: true });
    await name.fill("Estimate");
    await page.getByRole("button", { name: "Rename", exact: true }).click();
    await expect.element(page.getByRole("dialog").getByText(TAKEN_ESTIMATE)).toBeInTheDocument();

    shell.state.failNext.set("core_execute:rename_field", refusal);
    await page.getByRole("button", { name: "Rename", exact: true }).click();
    await expect.poll(() => shell.callsOf("core_execute:rename_field")).toHaveLength(2);
    await expect.element(page.getByRole("dialog").getByText(TAKEN_ESTIMATE)).toBeInTheDocument();
    await expect.element(name).toHaveAttribute("aria-invalid", "true");
  });

  it("clears the refusal at the name of the rename dialog when the name is edited", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:rename_field",
      refuse({ kind: "validation", message: TAKEN_ESTIMATE }),
    );
    await renderApp("/settings/fields/f1");
    await page.getByRole("button", { name: "Rename field", exact: true }).click();
    const name = page.getByRole("textbox", { name: "Field name", exact: true });
    await name.fill("Estimate");
    await page.getByRole("button", { name: "Rename", exact: true }).click();
    await expect.element(page.getByRole("dialog").getByText(TAKEN_ESTIMATE)).toBeInTheDocument();
    await expect.element(name).toHaveAttribute("aria-invalid", "true");

    await name.fill("Impact");
    expect(page.getByText(TAKEN_ESTIMATE).elements()).toHaveLength(0);
    await expect.element(name).not.toHaveAttribute("aria-invalid", "true");

    await name.fill("");
    await page.getByRole("button", { name: "Rename", exact: true }).click();
    await expect.element(page.getByText("Enter a name.", { exact: true })).toBeInTheDocument();
    await name.fill("I");
    expect(page.getByText("Enter a name.", { exact: true }).elements()).toHaveLength(0);
  });

  it("makes the field required, with the note that items without a value are incomplete", async () => {
    const shell = seed();
    await renderApp("/settings/fields/f1");
    await expect
      .element(
        page.getByText(
          "Items need a value for a required field. Existing items without a value are not changed; they show as incomplete.",
          { exact: true },
        ),
      )
      .toBeInTheDocument();
    const required = page.getByRole("switch", { name: "Required", exact: true });
    await expect.element(required).not.toBeChecked();
    await required.click();

    await expect.element(required).toBeChecked();
    expect(lastCommand(shell, "set_field_required")).toEqual({
      type: "set_field_required",
      field: "f1",
      required: true,
    });

    await required.click();
    await expect.element(required).not.toBeChecked();
    expect(lastCommand(shell, "set_field_required")).toEqual({
      type: "set_field_required",
      field: "f1",
      required: false,
    });
  });

  it("shows the refusal of the required switch under it", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:set_field_required",
      refuse({ kind: "validation", message: "field f1 is deleted" }),
    );
    await renderApp("/settings/fields/f1");
    await page.getByRole("switch", { name: "Required", exact: true }).click();
    await expect.element(page.getByText("field f1 is deleted", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByRole("switch", { name: "Required", exact: true })).not.toBeChecked();
  });

  it("adds an option last", async () => {
    const shell = seed();
    await renderApp("/settings/fields/f1");
    await page.getByRole("textbox", { name: "New option name", exact: true }).fill("Critical");
    await page.getByRole("button", { name: "Add option", exact: true }).click();

    await expect.poll(optionNames).toEqual(["Low", "Medium", "High", "Critical"]);
    expect(lastCommand(shell, "add_field_option")).toEqual({
      type: "add_field_option",
      field: "f1",
      name: "Critical",
      after: null,
    });
    await expect
      .element(page.getByRole("textbox", { name: "New option name", exact: true }))
      .toHaveValue("");
  });

  it("keeps the next option name typed while an add runs, and clears the field when none was typed", async () => {
    const shell = seed();
    let release = () => {};
    shell.state.gates.set(
      "core_execute:add_field_option",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderApp("/settings/fields/f1");
    const input = page.getByRole("textbox", { name: "New option name", exact: true });
    await input.fill("Backend");
    await page.getByRole("button", { name: "Add option", exact: true }).click();
    await expect.element(page.getByRole("button", { name: "Add option", exact: true })).toBeDisabled();
    await input.fill("Frontend");

    release();
    await expect.poll(optionNames).toEqual(["Low", "Medium", "High", "Backend"]);
    await expect.element(input).toHaveValue("Frontend");

    shell.state.gates.delete("core_execute:add_field_option");
    await page.getByRole("button", { name: "Add option", exact: true }).click();
    await expect.poll(optionNames).toEqual(["Low", "Medium", "High", "Backend", "Frontend"]);
    await expect.element(input).toHaveValue("");
  });

  it("shows EmptyOptionName at the add control and keeps the options", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:add_field_option",
      refuse({ kind: "validation", message: "invalid: an option name is empty" }),
    );
    await renderApp("/settings/fields/f1");
    await page.getByRole("button", { name: "Add option", exact: true }).click();
    await expect.element(page.getByText("invalid: an option name is empty", { exact: true })).toBeInTheDocument();
    expect(lastCommand(shell, "add_field_option")).toEqual({
      type: "add_field_option",
      field: "f1",
      name: "",
      after: null,
    });
    await expect.poll(optionNames).toEqual(["Low", "Medium", "High"]);
  });

  it("shows FieldHasNoOptions at the add control", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:add_field_option",
      refuse({ kind: "validation", message: "invalid: a Number field has no options" }),
    );
    await renderApp("/settings/fields/f1");
    await page.getByRole("textbox", { name: "New option name", exact: true }).fill("Critical");
    await page.getByRole("button", { name: "Add option", exact: true }).click();
    await expect
      .element(page.getByText("invalid: a Number field has no options", { exact: true }))
      .toBeInTheDocument();
    await expect
      .element(page.getByRole("textbox", { name: "New option name", exact: true }))
      .toHaveValue("Critical");
  });

  it("clears the refusal at the add control when the name is edited", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:add_field_option",
      refuse({ kind: "validation", message: "invalid: an option name is empty" }),
    );
    await renderApp("/settings/fields/f1");
    const name = page.getByRole("textbox", { name: "New option name", exact: true });
    await page.getByRole("button", { name: "Add option", exact: true }).click();
    await expect.element(page.getByText("invalid: an option name is empty", { exact: true })).toBeInTheDocument();
    await expect.element(name).toHaveAttribute("aria-invalid", "true");

    await name.fill("Critical");
    expect(page.getByText("invalid: an option name is empty", { exact: true }).elements()).toHaveLength(0);
    await expect.element(name).not.toHaveAttribute("aria-invalid", "true");
  });

  it("clears the refusal at the option being renamed when the name is edited", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:rename_field_option",
      refuse({ kind: "validation", message: "invalid: an option name is empty" }),
    );
    await renderApp("/settings/fields/f1");
    await chooseAction("Medium", "Rename…");
    const name = page.getByRole("textbox", { name: "Option name", exact: true });
    await name.fill("");
    await page.getByRole("button", { name: "Save", exact: true }).click();
    await expect.element(page.getByText("invalid: an option name is empty", { exact: true })).toBeInTheDocument();

    await name.fill("Moderate");
    expect(page.getByText("invalid: an option name is empty", { exact: true }).elements()).toHaveLength(0);
  });

  it("renames an option", async () => {
    const shell = seed();
    await renderApp("/settings/fields/f1");
    await chooseAction("Medium", "Rename…");
    const name = page.getByRole("textbox", { name: "Option name", exact: true });
    await expect.element(name).toHaveValue("Medium");
    await name.fill("Moderate");
    await page.getByRole("button", { name: "Save", exact: true }).click();

    await expect.poll(optionNames).toEqual(["Low", "Moderate", "High"]);
    expect(lastCommand(shell, "rename_field_option")).toEqual({
      type: "rename_field_option",
      field: "f1",
      option: "f1-o2",
      name: "Moderate",
    });
  });

  it("does not take typing in the option name while the rename runs", async () => {
    const shell = seed();
    let release = () => {};
    shell.state.gates.set(
      "core_execute:rename_field_option",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderApp("/settings/fields/f1");
    await chooseAction("Medium", "Rename…");
    const name = page.getByRole("textbox", { name: "Option name", exact: true });
    await name.fill("Moderate");
    await page.getByRole("button", { name: "Save", exact: true }).click();
    await expect.element(name).toHaveAttribute("readonly");
    await userEvent.keyboard("XYZ");
    await expect.element(name).toHaveValue("Moderate");

    release();
    await expect.poll(optionNames).toEqual(["Low", "Moderate", "High"]);
    expect(lastCommand(shell, "rename_field_option")).toMatchObject({ name: "Moderate" });
  });

  it("shows EmptyOptionName at the option being renamed and keeps it open", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:rename_field_option",
      refuse({ kind: "validation", message: "invalid: an option name is empty" }),
    );
    await renderApp("/settings/fields/f1");
    await chooseAction("Medium", "Rename…");
    await page.getByRole("textbox", { name: "Option name", exact: true }).fill("");
    await page.getByRole("button", { name: "Save", exact: true }).click();

    await expect.element(page.getByText("invalid: an option name is empty", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByRole("textbox", { name: "Option name", exact: true })).toBeInTheDocument();
  });

  it("moves an option up and down, between its neighbours", async () => {
    const shell = seed();
    await renderApp("/settings/fields/f1");
    await page.getByRole("button", { name: "Move High up", exact: true }).click();
    await expect.poll(optionNames).toEqual(["Low", "High", "Medium"]);
    expect(lastCommand(shell, "reorder_field_option")).toEqual({
      type: "reorder_field_option",
      field: "f1",
      option: "f1-o3",
      between: ["f1-o1", "f1-o2"],
    });

    await page.getByRole("button", { name: "Move Low down", exact: true }).click();
    await expect.poll(optionNames).toEqual(["High", "Low", "Medium"]);
    expect(lastCommand(shell, "reorder_field_option")).toEqual({
      type: "reorder_field_option",
      field: "f1",
      option: "f1-o1",
      between: ["f1-o3", "f1-o2"],
    });

    await expect.element(page.getByRole("button", { name: "Move Medium down", exact: true })).toBeDisabled();
    await expect.element(page.getByRole("button", { name: "Move High up", exact: true })).toBeDisabled();
  });

  it("deletes an option after the confirmation", async () => {
    const shell = seed();
    await renderApp("/settings/fields/f1");
    await chooseAction("Medium", "Delete option");
    await expect
      .element(page.getByText('Delete option "Medium"?', { exact: true }))
      .toBeInTheDocument();
    expect(shell.callsOf("core_execute:delete_field_option")).toHaveLength(0);
    await page.getByRole("button", { name: "Delete option", exact: true }).click();

    await expect.poll(optionNames).toEqual(["Low", "High"]);
    expect(lastCommand(shell, "delete_field_option")).toEqual({
      type: "delete_field_option",
      field: "f1",
      option: "f1-o2",
    });
  });

  it("deletes the field after the confirmation and shows it among the deleted ones", async () => {
    const shell = seed();
    const { router } = await renderApp("/settings/fields/f2");
    await page.getByRole("button", { name: "Delete field", exact: true }).click();
    await expect
      .element(page.getByText('Delete field "Estimate"?', { exact: true }))
      .toBeInTheDocument();
    expect(shell.callsOf("core_execute:delete_field")).toHaveLength(0);
    await page.getByRole("alertdialog").getByRole("button", { name: "Delete field", exact: true }).click();

    await expect
      .element(page.getByRole("region", { name: "Deleted fields" }).getByText("Estimate", { exact: true }))
      .toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/settings/fields");
    expect(lastCommand(shell, "delete_field")).toEqual({ type: "delete_field", field: "f2" });
  });
});

describe("dismissing a field dialog while its command runs", () => {
  /** Holds the command `key` until `release` is called. */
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

  /** Tries Cancel, the close button (a dialog has one) and Escape, and sees `dialog` stay open. */
  async function tryToDismiss(dialog: ReturnType<typeof page.getByRole>, closeButton: boolean) {
    await expect.element(cancel()).toBeDisabled();
    if (closeButton) {
      await expect.element(page.getByRole("button", { name: "Close", exact: true })).toBeDisabled();
    }
    await userEvent.keyboard("{Escape}");
    await new Promise((resolve) => setTimeout(resolve, 400));
    await expect.element(dialog).toBeInTheDocument();
  }

  async function openCreate() {
    await renderApp("/settings/fields");
    await page.getByRole("button", { name: "New field", exact: true }).click();
    await page.getByRole("textbox", { name: "Field name", exact: true }).fill("Due by");
    return page.getByRole("dialog", { name: "New field" });
  }

  async function openRename() {
    await renderApp("/settings/fields/f1");
    await page.getByRole("button", { name: "Rename field", exact: true }).click();
    await page.getByRole("textbox", { name: "Field name", exact: true }).fill("Impact");
    return page.getByRole("dialog", { name: "Rename field" });
  }

  async function openDelete() {
    await renderApp("/settings/fields/f2");
    await page.getByRole("button", { name: "Delete field", exact: true }).click();
    return page.getByRole("alertdialog", { name: 'Delete field "Estimate"?' });
  }

  it("keeps the new field dialog open until the field is created", async () => {
    const shell = seed();
    const dialog = await openCreate();
    const release = hold(shell, "core_execute:create_field");
    await page.getByRole("button", { name: "Create field", exact: true }).click();

    await tryToDismiss(dialog, true);
    release();
    await expect.element(dialog).not.toBeInTheDocument();
    await expect.element(page.getByRole("link", { name: "Due by", exact: true })).toBeInTheDocument();
    expect(shell.callsOf("core_execute:create_field")).toHaveLength(1);
  });

  it("can dismiss the new field dialog again once the command is refused", async () => {
    const shell = seed();
    const dialog = await openCreate();
    shell.state.failNext.set(
      "core_execute:create_field",
      refuse({ kind: "validation", message: TAKEN_SEVERITY }),
    );
    const release = hold(shell, "core_execute:create_field");
    await page.getByRole("button", { name: "Create field", exact: true }).click();

    await tryToDismiss(dialog, true);
    release();
    await expect.element(page.getByText(TAKEN_SEVERITY)).toBeInTheDocument();
    await expect.element(cancel()).toBeEnabled();
    await userEvent.keyboard("{Escape}");
    await expect.element(dialog).not.toBeInTheDocument();
  });

  it("keeps the rename field dialog open until the field is renamed", async () => {
    const shell = seed();
    const dialog = await openRename();
    const release = hold(shell, "core_execute:rename_field");
    await page.getByRole("button", { name: "Rename", exact: true }).click();

    await tryToDismiss(dialog, true);
    release();
    await expect.element(dialog).not.toBeInTheDocument();
    await expect
      .element(page.getByRole("heading", { level: 1, name: "Impact", exact: true }))
      .toBeInTheDocument();
    expect(shell.callsOf("core_execute:rename_field")).toHaveLength(1);
  });

  it("can dismiss the rename field dialog again once the command is refused", async () => {
    const shell = seed();
    const dialog = await openRename();
    shell.state.failNext.set(
      "core_execute:rename_field",
      refuse({ kind: "validation", message: TAKEN_ESTIMATE }),
    );
    const release = hold(shell, "core_execute:rename_field");
    await page.getByRole("button", { name: "Rename", exact: true }).click();

    await tryToDismiss(dialog, true);
    release();
    await expect.element(dialog.getByText(TAKEN_ESTIMATE)).toBeInTheDocument();
    await expect.element(cancel()).toBeEnabled();
    await userEvent.keyboard("{Escape}");
    await expect.element(dialog).not.toBeInTheDocument();
  });

  it("keeps the delete field confirmation open until the field is deleted", async () => {
    const shell = seed();
    const dialog = await openDelete();
    const release = hold(shell, "core_execute:delete_field");
    await dialog.getByRole("button", { name: "Delete field", exact: true }).click();

    await tryToDismiss(dialog, false);
    release();
    await expect.element(dialog).not.toBeInTheDocument();
    expect(shell.callsOf("core_execute:delete_field")).toHaveLength(1);
  });

  it("can dismiss the delete field confirmation again once the command is refused", async () => {
    const shell = seed();
    const dialog = await openDelete();
    shell.state.failNext.set(
      "core_execute:delete_field",
      refuse({ kind: "validation", message: "invalid: field f2 is already deleted" }),
    );
    const release = hold(shell, "core_execute:delete_field");
    await dialog.getByRole("button", { name: "Delete field", exact: true }).click();

    await tryToDismiss(dialog, false);
    release();
    await expect.element(dialog.getByText("invalid: field f2 is already deleted")).toBeInTheDocument();
    await expect.element(cancel()).toBeEnabled();
    await userEvent.keyboard("{Escape}");
    await expect.element(dialog).not.toBeInTheDocument();
  });
});

describe("in a read-only workspace", () => {
  const button = (name: string) => page.getByRole("button", { name, exact: true });

  it("lists the fields with New field, the menus and Restore disabled", async () => {
    const shell = seed({ readOnly: true });
    await renderApp("/settings/fields");
    await expect.element(page.getByRole("link", { name: "Severity", exact: true })).toBeInTheDocument();
    await expect.element(rowIn("Fields", "Estimate")).toBeInTheDocument();
    await expect.element(rowIn("Deleted fields", "Customer")).toBeInTheDocument();
    await expect.element(button("New field")).toBeDisabled();
    await expect.element(button("Severity actions")).toBeDisabled();
    await expect.element(button("Estimate actions")).toBeDisabled();
    await expect.element(button("Restore Customer")).toBeDisabled();
    expect(shell.callsOf("core_execute")).toHaveLength(0);
  });

  it("disables the create action of the empty list", async () => {
    const shell = installMockCore({ readOnly: true });
    await renderApp("/settings/fields");
    await expect.element(page.getByText("No custom fields yet", { exact: true })).toBeInTheDocument();
    await expect.element(button("Create a field")).toBeDisabled();
    await expect.element(button("New field")).toBeDisabled();
    expect(shell.callsOf("core_execute")).toHaveLength(0);
  });

  it("shows the page of a field with its name, type, required switch and options, and none of their controls enabled", async () => {
    const shell = seed({ readOnly: true });
    await renderApp("/settings/fields/f1");
    await expect.poll(optionNames).toEqual(["Low", "Medium", "High"]);
    await expect.element(page.getByRole("heading", { level: 1, name: "Severity", exact: true })).toBeInTheDocument();
    await expect.element(button("Rename field")).toBeDisabled();
    await expect.element(button("Change type…")).toBeDisabled();
    await expect.element(button("Delete field")).toBeDisabled();
    await expect.element(page.getByRole("switch", { name: "Required", exact: true })).toBeDisabled();
    for (const name of ["Low", "Medium", "High"]) {
      await expect.element(button(`Move ${name} up`)).toBeDisabled();
      await expect.element(button(`Move ${name} down`)).toBeDisabled();
      await expect.element(button(`${name} actions`)).toBeDisabled();
    }
    await expect.element(page.getByRole("textbox", { name: "New option name", exact: true })).toBeDisabled();
    await expect.element(button("Add option")).toBeDisabled();
    expect(shell.callsOf("core_execute")).toHaveLength(0);
  });
});

