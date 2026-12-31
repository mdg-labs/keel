// The calendar and select popups of the editors are placed by the stylesheet; without it they
// flip between sides while they open, so a click can miss.
import { openUrl } from "@tauri-apps/plugin-opener";
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import type { FieldDef_Serialize, FieldType, JsonValue } from "@/lib/bindings.gen";
import { renderApp } from "@/features/shell/render-app";
import { query } from "@/lib/core";
import { WORKSPACE_INFO_KEY } from "@/lib/use-core";
import { installMatchMedia } from "@/test/match-media";
import { field as plainField, node, PERSON, person, workflow, workspaceInfo } from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
import { setViewport } from "@/test/viewport";
import { installDetailCore } from "../detail-core";
import { ItemDetailPanel } from "../panel";
import { customFieldsSlot } from "./fields-section";
import { openInBrowser } from "./url";

vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn().mockResolvedValue(undefined) }));

type Core = ReturnType<typeof installDetailCore>;

/** IDs as the core writes them: lower-case UUIDv7s, which is all it reads as an option or a person. */
const uuid = (n: number) => `018f0000-0000-7000-8000-${n.toString(16).padStart(12, "0")}`;
const U1 = uuid(0xa1);
const U2 = uuid(0xa2);
const numbered = new Map<string, number>();
/** The ID of the `n`th option of the field `fieldId`. */
function opt(fieldId: string, n: number): string {
  if (!numbered.has(fieldId)) numbered.set(fieldId, numbered.size + 1);
  return uuid(0x1000 + (numbered.get(fieldId) ?? 0) * 0x10 + n);
}

/** A live field, its options named in order and identified by `opt`. */
function field(id: string, name: string, type: FieldType, options: string[] = []): FieldDef_Serialize {
  const definition = plainField(id, name, type, options);
  definition.options.forEach((option, at) => {
    option.id = opt(id, at + 1);
  });
  return definition;
}

/** The messages the core gives for these refusals (`FieldError` behind `invalid: `). */
const REQUIRED = (id: string) => `invalid: field ${id} is required and needs a value`;
const NOT_FINITE = "invalid: a number must be finite";
const DOES_NOT_FIT = "does not fit this field's type";
const BAD_URL = "invalid: a URL must be absolute and start with http:// or https://";

/** A value as the document stores it: written together with the type it was written as. */
const stored = (type: FieldType, value: JsonValue) => ({ type, value });

/** A core with the project `p1` that has `fields` enabled, three people (one deleted) and the task `i1`. */
function seed(fields: FieldDef_Serialize[], held: Record<string, JsonValue> = {}): Core {
  const core = installDetailCore();
  const project = node("p1", "project", "KEEL", "Keel");
  project.workflow = "w1";
  project.enabled_fields = fields.map((definition) => definition.id);
  core.state.projects.push(project);
  core.state.workflows.push(
    workflow("w1", [{ id: "s-todo", name: "To do", category: "todo", color: "#6b7280" }]),
  );
  core.state.people.push(
    person(PERSON, "Me"),
    person(U1, "Ada Lovelace"),
    person(U2, "Gone Person", true),
  );
  core.state.fields.push(...fields);
  const item = node("i1", "task", "KEEL-1", "Write the docs");
  item.status = "s-todo";
  item.field_values = held;
  core.state.items.push(item);
  return core;
}

const onOpenProjectSettings = vi.fn();
const onClose = vi.fn();

/** Opens the panel; `readOnly` has it know the workspace is read-only, as the shell does once it has opened it. */
async function open(options: { readOnly?: boolean } = {}) {
  const { client } = await renderWithCore(
    <ItemDetailPanel
      itemId="i1"
      onClose={onClose}
      slots={{ customFields: customFieldsSlot({ onOpenProjectSettings }) }}
    />,
  );
  if (options.readOnly) client.setQueryData(WORKSPACE_INFO_KEY, workspaceInfo(true));
}

/** The Enter that confirms a candidate of an input method: the browser marks it as composing. */
function enterWhileComposing(element: Element) {
  element.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", isComposing: true, bubbles: true, cancelable: true }));
}

/** The button that shows the value of the field `name` at rest; its name carries the value. */
const valueButton = (name: string) => page.getByRole("button", { name: new RegExp(`^${name}(: |$)`) });
const textbox = (name: string) => page.getByRole("textbox", { name, exact: true });
const combobox = (name: string) => page.getByRole("combobox", { name, exact: true });
const option = (name: string) => page.getByRole("option", { name, exact: true });
const row = (id: string) => page.elementLocator(document.querySelector(`[data-field="${id}"]`)!);
/** The texts of the chips in the row of a field, in the order they are drawn. */
const chips = (id: string) =>
  [...document.querySelectorAll(`[data-field="${id}"] [data-slot=chip]`)].map((chip) => chip.textContent);

/** Activates the value of the field `name` and returns the input that takes its place. */
async function activate(name: string) {
  await valueButton(name).click();
  await expect.element(textbox(name)).toHaveFocus();
  return textbox(name);
}

/** Holds every `set_field_value` until the returned function is called. */
function holdCommands(core: Core): () => void {
  let release: () => void = () => {};
  core.state.commandGates.set(
    "set_field_value",
    new Promise<void>((resolve) => {
      release = resolve;
    }),
  );
  return () => {
    core.state.commandGates.delete("set_field_value");
    release();
  };
}

const sent = (core: Core) => core.commandsOf("set_field_value");
const held = (core: Core, id: string) => core.state.items[0]?.field_values[id];

beforeEach(() => {
  installMatchMedia(false);
  onOpenProjectSettings.mockReset();
  onClose.mockReset();
  vi.mocked(openUrl).mockReset().mockResolvedValue(undefined);
});

afterEach(async () => {
  await cleanup();
  clearMocks();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("a text field", () => {
  const notes = field("f-notes", "Notes", "text");

  it("sets the typed text and shows it after the refetch", async () => {
    const core = seed([notes]);
    await open();
    const input = page.getByRole("textbox", { name: "Notes", exact: true });
    await input.fill("Needs review");
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => sent(core)).toEqual([
      { type: "set_field_value", item: "i1", field: "f-notes", value: "Needs review" },
    ]);
    await expect.poll(() => held(core, "f-notes")).toEqual(stored("text", "Needs review"));
    await expect.element(input).toHaveValue("Needs review");
  });

  it("clears the value when the text is emptied", async () => {
    const core = seed([notes], { "f-notes": stored("text", "Needs review") });
    await open();
    const input = page.getByRole("textbox", { name: "Notes", exact: true });
    await expect.element(input).toHaveValue("Needs review");
    await input.fill("");
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => sent(core)).toEqual([
      { type: "set_field_value", item: "i1", field: "f-notes", value: null },
    ]);
    await expect.poll(() => held(core, "f-notes")).toBeUndefined();
    await expect.element(input).toHaveValue("");
  });

  it("keeps focus and sends nothing for an Enter that confirms an input method's candidate", async () => {
    const core = seed([notes]);
    await open();
    const input = page.getByRole("textbox", { name: "Notes", exact: true });
    await input.fill("Needs review");
    enterWhileComposing(input.element());
    expect(document.activeElement).toBe(input.element());
    await query({ type: "list_people" });
    expect(sent(core)).toEqual([]);
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => sent(core)).toEqual([
      { type: "set_field_value", item: "i1", field: "f-notes", value: "Needs review" },
    ]);
  });

  it("sends nothing for text that was not changed", async () => {
    const core = seed([notes], { "f-notes": stored("text", "Needs review") });
    await open();
    await page.getByRole("textbox", { name: "Notes", exact: true }).click();
    await userEvent.keyboard("{Enter}");
    expect(sent(core)).toEqual([]);
  });
});

describe("a number field", () => {
  const estimate = field("f-est", "Estimate", "number");

  it("shows the number as a value button, with no field and no steppers at rest", async () => {
    seed([estimate], { "f-est": stored("number", 8) });
    await open();
    await expect.element(valueButton("Estimate")).toHaveTextContent("8");
    await expect.element(textbox("Estimate")).not.toBeInTheDocument();
    expect(row("f-est").getByRole("button").elements()).toHaveLength(1);
  });

  it("sets the typed number as a JSON number and gives the focus back to the value", async () => {
    const core = seed([estimate]);
    await open();
    await (await activate("Estimate")).fill("12.5");
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => sent(core)).toEqual([
      { type: "set_field_value", item: "i1", field: "f-est", value: 12.5 },
    ]);
    await expect.poll(() => held(core, "f-est")).toEqual(stored("number", 12.5));
    await expect.element(valueButton("Estimate")).toHaveFocus();
    await expect.element(valueButton("Estimate")).toHaveTextContent("12.5");
    await expect.element(textbox("Estimate")).not.toBeInTheDocument();
  });

  it("is activated and left with the keyboard alone", async () => {
    const core = seed([estimate]);
    await open();
    (valueButton("Estimate").element() as HTMLElement).focus();
    await userEvent.keyboard("{Enter}");
    await expect.element(textbox("Estimate")).toHaveFocus();
    await userEvent.keyboard("7{Enter}");
    await expect.poll(() => sent(core)).toEqual([
      { type: "set_field_value", item: "i1", field: "f-est", value: 7 },
    ]);
    await expect.element(valueButton("Estimate")).toHaveFocus();
  });

  it("keeps focus and sends nothing for an Enter that confirms an input method's candidate", async () => {
    const core = seed([estimate]);
    await open();
    const input = await activate("Estimate");
    await input.fill("12");
    enterWhileComposing(input.element());
    expect(document.activeElement).toBe(input.element());
    await query({ type: "list_people" });
    expect(sent(core)).toEqual([]);
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => sent(core)).toEqual([
      { type: "set_field_value", item: "i1", field: "f-est", value: 12 },
    ]);
  });

  it("sends nothing on Escape, keeps the panel open and gives the focus back", async () => {
    const core = seed([estimate], { "f-est": stored("number", 8) });
    await open();
    await (await activate("Estimate")).fill("9");
    await userEvent.keyboard("{Escape}");
    await expect.element(valueButton("Estimate")).toHaveFocus();
    await expect.element(valueButton("Estimate")).toHaveTextContent("8");
    await query({ type: "list_people" });
    expect(sent(core)).toEqual([]);
    expect(onClose).not.toHaveBeenCalled();
  });

  it("sends what was typed when the field is left, and the focus goes where it was sent", async () => {
    const core = seed([estimate, field("f-notes", "Notes", "text")]);
    await open();
    await (await activate("Estimate")).fill("9");
    await userEvent.tab();
    await expect.element(textbox("Notes")).toHaveFocus();
    await expect.poll(() => sent(core)).toEqual([
      { type: "set_field_value", item: "i1", field: "f-est", value: 9 },
    ]);
  });

  it("sends nothing for a number that is only looked at, also one with more decimals than shown", async () => {
    const core = seed([estimate], { "f-est": stored("number", 1.23456) });
    await open();
    await activate("Estimate");
    await userEvent.tab();
    await expect.element(textbox("Estimate")).not.toBeInTheDocument();
    await query({ type: "list_people" });
    expect(sent(core)).toEqual([]);
  });

  it("sets zero, which is a value", async () => {
    const core = seed([estimate]);
    await open();
    await (await activate("Estimate")).fill("0");
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => sent(core)).toEqual([
      { type: "set_field_value", item: "i1", field: "f-est", value: 0 },
    ]);
  });

  it("sets the number an arrow key steps to", async () => {
    const core = seed([estimate], { "f-est": stored("number", 8) });
    await open();
    await activate("Estimate");
    await userEvent.keyboard("{ArrowUp}");
    await expect.poll(() => sent(core)).toEqual([
      { type: "set_field_value", item: "i1", field: "f-est", value: 9 },
    ]);
    await expect.poll(() => held(core, "f-est")).toEqual(stored("number", 9));
  });

  it("clears the value when the input is emptied", async () => {
    const core = seed([estimate], { "f-est": stored("number", 8) });
    await open();
    const input = await activate("Estimate");
    await expect.element(input).toHaveValue("8");
    await input.fill("");
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => sent(core)).toEqual([
      { type: "set_field_value", item: "i1", field: "f-est", value: null },
    ]);
    await expect.poll(() => held(core, "f-est")).toBeUndefined();
    await expect.element(valueButton("Estimate")).toHaveTextContent("None");
  });

  it("shows the message of the core for a number it refuses and keeps the held one", async () => {
    const core = seed([estimate], { "f-est": stored("number", 8) });
    core.state.refuseNext.set("set_field_value", { kind: "validation", message: NOT_FINITE });
    await open();
    await (await activate("Estimate")).fill("9");
    await userEvent.keyboard("{Enter}");
    await expect.element(page.getByRole("alert")).toHaveTextContent(NOT_FINITE);
    await expect.element(valueButton("Estimate")).toHaveAttribute("aria-invalid", "true");
    await expect.element(valueButton("Estimate")).toHaveTextContent("8");
    await expect.element(valueButton("Estimate")).toHaveFocus();
    expect(held(core, "f-est")).toEqual(stored("number", 8));
  });
});

describe("a date field", () => {
  const due = field("f-due", "Due by", "date");

  it("sets the day picked in the calendar as a date-only value", async () => {
    const core = seed([due], { "f-due": stored("date", "2026-03-10") });
    await open();
    await page.getByRole("button", { name: "Due by", exact: true }).click();
    await page.getByRole("button", { name: /March 18th, 2026/ }).click();
    await expect.poll(() => sent(core)).toEqual([
      { type: "set_field_value", item: "i1", field: "f-due", value: "2026-03-18" },
    ]);
    await expect
      .element(page.getByRole("button", { name: "Due by", exact: true }))
      .toHaveTextContent("Mar 18, 2026");
    await expect.element(page.getByRole("button", { name: "Due by", exact: true })).toHaveFocus();
  });

  it("shows the refusal of the core, marks the value and keeps the focus on it", async () => {
    const core = seed([{ ...due, required: true }], { "f-due": stored("date", "2026-03-10") });
    await open();
    const value = page.getByRole("button", { name: "Due by", exact: true });
    await value.click();
    await page.getByRole("button", { name: "Clear due by" }).click();
    await expect.element(page.getByRole("alert")).toHaveTextContent(REQUIRED("f-due"));
    await expect.element(value).toHaveAttribute("aria-invalid", "true");
    await expect.element(value).toHaveFocus();
    expect(held(core, "f-due")).toEqual(stored("date", "2026-03-10"));
  });

  it("clears the value", async () => {
    const core = seed([due], { "f-due": stored("date", "2026-03-10") });
    await open();
    await page.getByRole("button", { name: "Due by", exact: true }).click();
    await page.getByRole("button", { name: "Clear due by" }).click();
    await expect.poll(() => sent(core)).toEqual([
      { type: "set_field_value", item: "i1", field: "f-due", value: null },
    ]);
    await expect
      .element(page.getByRole("button", { name: "Due by", exact: true }))
      .toHaveTextContent("None");
  });
});

describe("a single select field", () => {
  const component = field("f-comp", "Component", "single_select", ["Core", "UI"]);

  it("sets the chosen option by its ID", async () => {
    const core = seed([component]);
    await open();
    await page.getByRole("combobox", { name: "Component", exact: true }).click();
    await page.getByRole("option", { name: "UI", exact: true }).click();
    await expect.poll(() => sent(core)).toEqual([
      { type: "set_field_value", item: "i1", field: "f-comp", value: opt("f-comp", 2) },
    ]);
    await expect
      .element(page.getByRole("combobox", { name: "Component", exact: true }))
      .toHaveTextContent("UI");
    await expect.element(combobox("Component")).toHaveFocus();
  });

  it("clears the value with the None choice", async () => {
    const core = seed([component], { "f-comp": stored("single_select", opt("f-comp", 1)) });
    await open();
    const trigger = page.getByRole("combobox", { name: "Component", exact: true });
    await expect.element(trigger).toHaveTextContent("Core");
    await trigger.click();
    await page.getByRole("option", { name: "None", exact: true }).click();
    await expect.poll(() => sent(core)).toEqual([
      { type: "set_field_value", item: "i1", field: "f-comp", value: null },
    ]);
    await expect.element(trigger).toHaveTextContent("None");
  });

  it("shows a held option that was deleted as deleted, and removes it", async () => {
    const definition = field("f-comp", "Component", "single_select", ["Core", "UI"]);
    definition.options[0]!.tombstone = { deleted_at: 0, deleted_by: PERSON };
    const core = seed([definition], { "f-comp": stored("single_select", opt("f-comp", 1)) });
    await open();
    const trigger = page.getByRole("combobox", { name: "Component", exact: true });
    await expect.element(trigger).toHaveTextContent("Core (deleted)");
    await trigger.click();
    await expect
      .element(page.getByRole("option", { name: "Core (deleted)", exact: true }))
      .toHaveAttribute("aria-disabled", "true");
    await page.getByRole("option", { name: "None", exact: true }).click();
    await expect.poll(() => sent(core)).toEqual([
      { type: "set_field_value", item: "i1", field: "f-comp", value: null },
    ]);
    await expect.element(trigger).toHaveTextContent("None");
  });
});

describe("a multi select field", () => {
  const labels = field("f-labels", "Labels", "multi_select", ["Backend", "Frontend", "Docs"]);
  const ids = (...numbers: number[]) => numbers.map((n) => opt("f-labels", n));
  const set = (value: JsonValue | null) => ({ type: "set_field_value", item: "i1", field: "f-labels", value });

  it("reads None and lists no option in its row", async () => {
    seed([labels]);
    await open();
    await expect.element(combobox("Labels")).toHaveTextContent("None");
    expect(row("f-labels").element().textContent).toBe("LabelsNone");
    expect(page.getByRole("option").elements()).toHaveLength(0);
    expect(page.getByRole("checkbox").elements()).toHaveLength(0);
  });

  it("shows the chosen options as chips, in the order of the field", async () => {
    seed([labels], { "f-labels": stored("multi_select", ids(3, 1)) });
    await open();
    await expect.poll(() => chips("f-labels")).toEqual(["Backend", "Docs"]);
    expect(row("f-labels").element().textContent).not.toContain("Frontend");
  });

  it("wraps chips that do not fit on one line", async () => {
    const many = field("f-many", "Many", "multi_select", [
      "Accessibility",
      "Documentation",
      "Internationalization",
      "Performance",
    ]);
    seed([many], { "f-many": stored("multi_select", [1, 2, 3, 4].map((n) => opt("f-many", n))) });
    await setViewport(420, 480);
    await open();
    await expect.poll(() => chips("f-many")).toHaveLength(4);
    const boxes = () =>
      [...document.querySelectorAll('[data-field="f-many"] [data-slot=chip]')].map((chip) => chip.getBoundingClientRect());
    await expect.poll(() => new Set(boxes().map((box) => box.top)).size).toBeGreaterThan(1);
    const trigger = combobox("Many").element().getBoundingClientRect();
    for (const box of boxes()) {
      expect(box.right).toBeLessThanOrEqual(trigger.right);
      expect(box.bottom).toBeLessThanOrEqual(trigger.bottom);
    }
    await setViewport(640, 480);
  });

  it("lists the options with a check on the chosen ones and sets them in the order of the field", async () => {
    const core = seed([labels]);
    await open();
    await combobox("Labels").click();
    await option("Docs").click();
    await expect.poll(() => sent(core)).toEqual([set(ids(3))]);
    await expect.element(option("Docs")).toHaveAttribute("aria-selected", "true");
    await expect.element(option("Backend")).toHaveAttribute("aria-selected", "false");
    await option("Backend").click();
    await expect.poll(() => sent(core).at(-1)).toEqual(set(ids(1, 3)));
    await expect.poll(() => chips("f-labels")).toEqual(["Backend", "Docs"]);
  });

  it("adds a second choice to the first while that one is still being saved", async () => {
    const core = seed([labels]);
    const release = holdCommands(core);
    await open();
    await combobox("Labels").click();
    await option("Docs").click();
    await option("Backend").click();
    release();
    await expect.poll(() => held(core, "f-labels")).toEqual(stored("multi_select", ids(1, 3)));
    await expect.poll(() => chips("f-labels")).toEqual(["Backend", "Docs"]);
  });

  it("is operated with the keyboard, and Escape closes the list and not the panel", async () => {
    const core = seed([labels]);
    await open();
    await expect.element(combobox("Labels")).toBeInTheDocument();
    (combobox("Labels").element() as HTMLElement).focus();
    await userEvent.keyboard("{Enter}");
    await expect.element(option("Backend")).toHaveFocus();
    await userEvent.keyboard("{ArrowDown}{Enter}");
    await expect.poll(() => sent(core)).toEqual([set(ids(2))]);
    await expect.element(option("Frontend")).toHaveFocus();
    await userEvent.keyboard("{Escape}");
    await expect.element(page.getByRole("listbox")).not.toBeInTheDocument();
    await expect.element(combobox("Labels")).toHaveFocus();
    expect(onClose).not.toHaveBeenCalled();
  });

  it("clears the value when the last option is unchecked", async () => {
    const core = seed([labels], { "f-labels": stored("multi_select", ids(2)) });
    await open();
    await combobox("Labels").click();
    await expect.element(option("Frontend")).toHaveAttribute("aria-selected", "true");
    await option("Frontend").click();
    await expect.poll(() => sent(core)).toEqual([set(null)]);
    await expect.element(option("Frontend")).toHaveAttribute("aria-selected", "false");
    await expect.element(combobox("Labels")).toHaveTextContent("None");
  });

  it("shows the refusal of the core, keeps the held options and the focus", async () => {
    const core = seed([{ ...labels, required: true }], { "f-labels": stored("multi_select", ids(2)) });
    await open();
    await combobox("Labels").click();
    await option("Frontend").click();
    await expect.element(page.getByRole("alert")).toHaveTextContent(REQUIRED("f-labels"));
    await expect.poll(() => chips("f-labels")).toEqual(["Frontend"]);
    await expect.element(option("Frontend")).toHaveAttribute("aria-selected", "true");
    await userEvent.keyboard("{Escape}");
    await expect.element(combobox("Labels")).toHaveFocus();
    await expect.element(combobox("Labels")).toHaveAttribute("aria-invalid", "true");
    expect(held(core, "f-labels")).toEqual(stored("multi_select", ids(2)));
  });

  it("shows a held option that was deleted as deleted, and removes it", async () => {
    const definition = field("f-labels", "Labels", "multi_select", ["Backend", "Frontend"]);
    definition.options[1]!.tombstone = { deleted_at: 0, deleted_by: PERSON };
    const core = seed([definition], { "f-labels": stored("multi_select", ids(1, 2)) });
    await open();
    await expect.poll(() => chips("f-labels")).toEqual(["Backend", "Frontend (deleted)"]);
    await combobox("Labels").click();
    await expect.element(option("Frontend (deleted)")).toHaveAttribute("aria-selected", "true");
    await option("Frontend (deleted)").click();
    await expect.poll(() => sent(core)).toEqual([set(ids(1))]);
    await expect.poll(() => chips("f-labels")).toEqual(["Backend"]);
    await expect.element(option("Frontend (deleted)")).not.toBeInTheDocument();
    await userEvent.keyboard("{Escape}");
    await expect.element(page.getByRole("listbox")).not.toBeInTheDocument();
    await expect.element(combobox("Labels")).toHaveFocus();
    expect(onClose).not.toHaveBeenCalled();
  });

  it("keeps the keyboard in the list when the deleted option that was unchecked leaves it", async () => {
    const definition = field("f-labels", "Labels", "multi_select", ["Backend", "Frontend"]);
    definition.options[1]!.tombstone = { deleted_at: 0, deleted_by: PERSON };
    seed([definition], { "f-labels": stored("multi_select", ids(1, 2)) });
    await open();
    await expect.element(combobox("Labels")).toBeInTheDocument();
    (combobox("Labels").element() as HTMLElement).focus();
    await userEvent.keyboard("{Enter}");
    await expect.element(option("Backend")).toHaveFocus();
    await userEvent.keyboard("{ArrowDown}{Enter}");
    await expect.element(option("Frontend (deleted)")).not.toBeInTheDocument();
    await userEvent.keyboard("{ArrowDown}");
    await expect.element(option("Backend")).toHaveFocus();
    await userEvent.keyboard("{Escape}");
    await expect.element(combobox("Labels")).toHaveFocus();
    await expect.element(combobox("Labels")).toHaveAttribute("aria-expanded", "false");
    expect(onClose).not.toHaveBeenCalled();
  });

  it("says in its list when the field has no option", async () => {
    seed([field("f-none", "Empty", "multi_select")]);
    await open();
    await combobox("Empty").click();
    await expect.element(page.getByText("No options", { exact: true })).toBeVisible();
  });
});

describe("a person field", () => {
  const reviewer = field("f-rev", "Reviewer", "person");

  it("shows no chevron, and its clear button only while the field is pointed at or focused", async () => {
    seed([reviewer], { "f-rev": stored("person", U1) });
    await open();
    await expect.element(combobox("Reviewer")).toHaveValue("Ada Lovelace");
    const clear = () => getComputedStyle(document.querySelector("[data-slot=combobox-clear]")!).opacity;
    await expect.poll(clear).toBe("0");
    expect(row("f-rev").getByRole("button").elements().filter((button) => button.checkVisibility())).toHaveLength(1);
    (combobox("Reviewer").element() as HTMLElement).focus();
    await expect.poll(clear).toBe("0.8");
  });

  it("sets the chosen person, and does not offer a deleted one", async () => {
    const core = seed([reviewer]);
    await open();
    await page.getByRole("combobox", { name: "Reviewer", exact: true }).click();
    await expect.element(page.getByRole("option", { name: "Gone Person" })).not.toBeInTheDocument();
    await page.getByRole("option", { name: "Ada Lovelace", exact: true }).click();
    await expect.poll(() => sent(core)).toEqual([
      { type: "set_field_value", item: "i1", field: "f-rev", value: U1 },
    ]);
    await expect
      .element(page.getByRole("combobox", { name: "Reviewer", exact: true }))
      .toHaveValue("Ada Lovelace");
  });

  it("clears the person", async () => {
    const core = seed([reviewer], { "f-rev": stored("person", U1) });
    await open();
    await expect
      .element(page.getByRole("combobox", { name: "Reviewer", exact: true }))
      .toHaveValue("Ada Lovelace");
    await page.getByRole("button", { name: "Clear Reviewer" }).click();
    await expect.poll(() => sent(core)).toEqual([
      { type: "set_field_value", item: "i1", field: "f-rev", value: null },
    ]);
    await expect.poll(() => held(core, "f-rev")).toBeUndefined();
  });

  it("shows a held person who was deleted as deleted, and removes them", async () => {
    const core = seed([reviewer], { "f-rev": stored("person", U2) });
    await open();
    await expect
      .element(page.getByRole("combobox", { name: "Reviewer", exact: true }))
      .toHaveValue("deleted person");
    await page.getByRole("button", { name: "Clear Reviewer" }).click();
    await expect.poll(() => sent(core)).toEqual([
      { type: "set_field_value", item: "i1", field: "f-rev", value: null },
    ]);
  });
});

describe("a checkbox field", () => {
  const billable = field("f-bill", "Billable", "checkbox");
  const box = () => page.getByRole("checkbox", { name: "Billable", exact: true });
  const actions = () => page.getByRole("button", { name: "Billable actions", exact: true });
  const clear = () => page.getByRole("menuitem", { name: "Clear value", exact: true });

  it("reads None while not set, with the checkbox as its only control", async () => {
    seed([billable]);
    await open();
    await expect.element(box()).not.toBeChecked();
    await expect.element(row("f-bill").getByText("None", { exact: true })).toBeInTheDocument();
    expect(page.getByRole("button", { name: /Billable/ }).elements()).toHaveLength(0);
  });

  it("sets true, then false, which is a value of its own", async () => {
    const core = seed([billable]);
    await open();
    await box().click();
    await expect.poll(() => held(core, "f-bill")).toEqual(stored("checkbox", true));
    await expect.element(box()).toBeChecked();
    await box().click();
    await expect.poll(() => sent(core)).toEqual([
      { type: "set_field_value", item: "i1", field: "f-bill", value: true },
      { type: "set_field_value", item: "i1", field: "f-bill", value: false },
    ]);
    await expect.poll(() => held(core, "f-bill")).toEqual(stored("checkbox", false));
    await expect.element(row("f-bill").getByText("None", { exact: true })).not.toBeInTheDocument();
  });

  it("clears the value from the row's menu, which is not the same as false", async () => {
    const core = seed([billable], { "f-bill": stored("checkbox", false) });
    await open();
    await actions().click();
    await clear().click();
    await expect.poll(() => sent(core)).toEqual([
      { type: "set_field_value", item: "i1", field: "f-bill", value: null },
    ]);
    await expect.poll(() => held(core, "f-bill")).toBeUndefined();
    await expect.element(row("f-bill").getByText("None", { exact: true })).toBeInTheDocument();
    await expect.element(actions()).not.toBeInTheDocument();
    await expect.element(box()).toHaveFocus();
  });

  it("is cleared with the keyboard alone, and the focus ends on the checkbox", async () => {
    const core = seed([billable], { "f-bill": stored("checkbox", true) });
    await open();
    await expect.element(box()).toBeInTheDocument();
    (box().element() as HTMLElement).focus();
    await userEvent.tab();
    await expect.element(actions()).toHaveFocus();
    await expect.poll(() => getComputedStyle(actions().element()).opacity).toBe("1");
    await userEvent.keyboard("{Enter}");
    await expect.element(clear()).toHaveFocus();
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => held(core, "f-bill")).toBeUndefined();
    await expect.element(actions()).not.toBeInTheDocument();
    await expect.element(box()).toHaveFocus();
  });

  it("returns the focus to the menu's button on Escape, and keeps the panel open", async () => {
    const core = seed([billable], { "f-bill": stored("checkbox", true) });
    await open();
    await actions().click();
    await expect.element(clear()).toBeVisible();
    await userEvent.keyboard("{Escape}");
    await expect.element(clear()).not.toBeInTheDocument();
    await expect.element(actions()).toHaveFocus();
    expect(onClose).not.toHaveBeenCalled();
    expect(sent(core)).toEqual([]);
  });

  it("shows the refusal of the core when it may not be cleared, and keeps the focus", async () => {
    const core = seed([{ ...billable, required: true }], { "f-bill": stored("checkbox", true) });
    await open();
    await actions().click();
    await clear().click();
    await expect.element(page.getByRole("alert")).toHaveTextContent(REQUIRED("f-bill"));
    await expect.element(box()).toBeChecked();
    await expect.element(box()).toHaveAttribute("aria-invalid", "true");
    await expect.element(box()).toHaveFocus();
    expect(held(core, "f-bill")).toEqual(stored("checkbox", true));
  });
});

describe("a URL field", () => {
  const link = field("f-link", "Link", "url");
  afterEach(() => setViewport(640, 480));
  const openButton = () => page.getByRole("button", { name: "Open Link in the browser" });
  const set = (value: JsonValue | null) => ({ type: "set_field_value", item: "i1", field: "f-link", value });

  it("sets the typed address and gives the focus back to the value", async () => {
    const core = seed([link]);
    await open();
    await (await activate("Link")).fill("https://example.com/spec");
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => sent(core)).toEqual([set("https://example.com/spec")]);
    await expect.poll(() => held(core, "f-link")).toEqual(stored("url", "https://example.com/spec"));
    await expect.element(valueButton("Link")).toHaveTextContent("example.com/spec");
    await expect.element(valueButton("Link")).toHaveFocus();
  });

  it("clears the address when the input is emptied", async () => {
    const core = seed([link], { "f-link": stored("url", "https://example.com/spec") });
    await open();
    await (await activate("Link")).fill("");
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => sent(core)).toEqual([set(null)]);
    await expect.poll(() => held(core, "f-link")).toBeUndefined();
    await expect.element(valueButton("Link")).toHaveTextContent("None");
    await expect.element(openButton()).not.toBeInTheDocument();
  });

  it("sends nothing on Escape, keeps the panel open and gives the focus back", async () => {
    const core = seed([link], { "f-link": stored("url", "https://example.com/spec") });
    await open();
    await (await activate("Link")).fill("https://example.com/other");
    await userEvent.keyboard("{Escape}");
    await expect.element(valueButton("Link")).toHaveFocus();
    await expect.element(valueButton("Link")).toHaveTextContent("example.com/spec");
    await query({ type: "list_people" });
    expect(sent(core)).toEqual([]);
    expect(onClose).not.toHaveBeenCalled();
  });

  it("shows the message of the core for an address it refuses and keeps the held one", async () => {
    const core = seed([link], { "f-link": stored("url", "https://example.com/spec") });
    core.state.refuseNext.set("set_field_value", { kind: "validation", message: BAD_URL });
    await open();
    await (await activate("Link")).fill("example.com");
    await userEvent.keyboard("{Enter}");
    await expect.element(page.getByRole("alert")).toHaveTextContent(BAD_URL);
    await expect.element(valueButton("Link")).toHaveAttribute("aria-invalid", "true");
    await expect.element(valueButton("Link")).toHaveTextContent("example.com/spec");
    await expect.element(valueButton("Link")).toHaveFocus();
    expect(held(core, "f-link")).toEqual(stored("url", "https://example.com/spec"));
  });

  it("keeps the focus on the value when an address is refused that would have been the first", async () => {
    const core = seed([link]);
    core.state.refuseNext.set("set_field_value", { kind: "validation", message: BAD_URL });
    await open();
    await (await activate("Link")).fill("example.com");
    await userEvent.keyboard("{Enter}");
    await expect.element(page.getByRole("alert")).toHaveTextContent(BAD_URL);
    await expect.element(valueButton("Link")).toHaveTextContent("None");
    await expect.element(valueButton("Link")).toHaveFocus();
  });

  it("sends what was typed when the window loses the focus, and keeps the field", async () => {
    const core = seed([link]);
    await open();
    const input = await activate("Link");
    await input.fill("https://example.com/spec");
    // What a window that loses the focus gives its focused input: the event, with the focus kept.
    input.element().dispatchEvent(new FocusEvent("focusout", { bubbles: true }));
    await expect.poll(() => sent(core)).toEqual([set("https://example.com/spec")]);
    await expect.element(input).toHaveFocus();
  });

  /**
   * What is seen of the address of "Link": whether its host is cut, whether `tail`, the end of the
   * host, is readable beside the ellipsis, whether the start of the host is, and whether the end of
   * the address is inside the value.
   */
  function shownAddress(tail: string) {
    const address = document.querySelector<HTMLElement>("[data-slot=address]")!;
    const part = (name: string) => address.querySelector<HTMLElement>(`[data-part=${name}]`);
    const host = part("host")!;
    const text = host.querySelector("bdi")!.firstChild as Text;
    const box = host.getBoundingClientRect();
    const rect = (from: number, to: number) => {
      const range = document.createRange();
      range.setStart(text, from);
      range.setEnd(text, to);
      return range.getBoundingClientRect();
    };
    const last = rect(text.length - tail.length, text.length);
    const cut = host.scrollWidth > host.clientWidth;
    const right = valueButton("Link").element().getBoundingClientRect().right;
    return {
      host: text.data,
      cut,
      // Where the host is cut, the ellipsis takes up to 12 px at its start.
      tailReadable: last.left >= box.left + (cut ? 12 : 0) - 0.5 && last.right <= box.right + 0.5,
      startReadable: rect(0, 1).left >= box.left - 0.5,
      endInside: part("end")!.getBoundingClientRect().right <= right + 0.5 && box.right <= right + 0.5,
    };
  }

  it("cuts a long address in the middle and keeps the host and the end of the path", async () => {
    const address = `https://docs.example.com/projects/keel/guides/${"migration/".repeat(8)}backup-and-restore.html`;
    seed([link], { "f-link": stored("url", address) });
    await setViewport(1024, 768);
    await open();
    await expect.element(valueButton("Link")).toBeInTheDocument();
    await expect.poll(() => shownAddress("docs.example.com")).toEqual({
      host: "docs.example.com",
      cut: false,
      tailReadable: true,
      startReadable: true,
      endInside: true,
    });
    const middle = document.querySelector<HTMLElement>("[data-part=middle]")!;
    expect(middle.scrollWidth).toBeGreaterThan(middle.clientWidth);
    expect(document.querySelector("[data-part=end]")).toHaveTextContent("ore.html");
  });

  it("gives the row of an address both columns", async () => {
    seed([field("f-est", "Estimate", "number"), link]);
    await setViewport(1024, 768);
    await open();
    await expect.element(valueButton("Link")).toBeInTheDocument();
    const width = (selector: string) => document.querySelector(selector)!.getBoundingClientRect().width;
    await expect.poll(() => width("[data-field=f-link]")).toBe(width("[data-slot=property-list]"));
    expect(width("[data-field=f-est]")).toBeLessThan(width("[data-slot=property-list]") / 2);
  });

  // Hosts that read as another site when their end is cut off.
  const SPOOF = "https://login.microsoftonline.com.session-check.example";
  const EVIL = "https://accounts.google.com.evil.example";
  const RAW = "https://raw.githubusercontent.com";
  const hostOf = (address: string) => new URL(address).host;

  it.each([`${SPOOF}/x`, SPOOF, `${EVIL}/signin`, EVIL, `${RAW}/org/repo/main/README.md`, RAW])(
    "shows the whole host of %s in the panel at its own width",
    async (address) => {
      seed([link], { "f-link": stored("url", address) });
      await setViewport(1024, 768);
      await open();
      await expect.element(valueButton("Link")).toBeInTheDocument();
      await expect.poll(() => shownAddress(hostOf(address))).toEqual({
        host: hostOf(address),
        cut: false,
        tailReadable: true,
        startReadable: true,
        endInside: true,
      });
    },
  );

  // Each at a window width where the value has no room for the whole host, with the end of the
  // host that has to stay readable there.
  it.each([
    { address: `${SPOOF}/x`, width: 360, tail: "session-check.example" },
    { address: SPOOF, width: 360, tail: "session-check.example" },
    { address: `${EVIL}/signin`, width: 360, tail: "evil.example" },
    { address: EVIL, width: 320, tail: "evil.example" },
    { address: `${RAW}/org/repo/main/README.md`, width: 360, tail: "ntent.com" },
    { address: RAW, width: 320, tail: "content.com" },
    // Wider than the value also in the panel at its own width.
    { address: `https://${"login.microsoftonline.com.".repeat(4)}session-check.example/x`, width: 1024, tail: "session-check.example" },
    { address: `https://${"login.microsoftonline.com.".repeat(4)}session-check.example`, width: 1024, tail: "session-check.example" },
  ])("cuts the host of $address at its start in a window $width px wide", async ({ address, width, tail }) => {
    seed([link], { "f-link": stored("url", address) });
    await setViewport(width, 768);
    await open();
    await expect.element(valueButton("Link")).toBeInTheDocument();
    await expect.poll(() => shownAddress(tail)).toEqual({
      host: hostOf(address),
      cut: true,
      tailReadable: true,
      startReadable: false,
      endInside: true,
    });
    // A cut path keeps room for its ellipsis, so that its end does not read as part of the host.
    const middle = document.querySelector<HTMLElement>("[data-part=middle]");
    if (middle) {
      const em = parseFloat(getComputedStyle(middle).fontSize);
      expect(middle.getBoundingClientRect().width).toBeGreaterThanOrEqual(2 * em);
    }
  });

  /**
   * How the address of the field `id` is drawn: its characters, the parts that are wider than their
   * text (a blank that is not in the address), the parts that do not start where the one before
   * ends, and whether one leaves the value. A part that is cut is narrower than its text: it is
   * filled by the ellipsis and what the browser leaves beside it, which is not measured.
   */
  function drawn(id: string) {
    const address = document.querySelector<HTMLElement>(`[data-field="${id}"] [data-slot=address]`)!;
    const right = address.closest("button")!.getBoundingClientRect().right;
    const parts = [...address.querySelectorAll<HTMLElement>("[data-part]")].map((part) => {
      const text = document.createRange();
      text.selectNodeContents(part);
      return { name: part.dataset.part, box: part.getBoundingClientRect(), text: text.getBoundingClientRect().width };
    });
    return {
      shown: address.textContent,
      padded: parts.filter((part) => part.box.width - part.text > 1).map((part) => part.name),
      apart: parts.slice(1).filter((part, n) => Math.abs(part.box.left - parts[n].box.right) > 1).map((part) => part.name),
      outside: parts.some((part) => part.box.right > right + 0.5),
    };
  }

  // From the width the window opens with down to one where some of these hosts no longer fit
  // beside their path.
  it.each([1280, 1024, 360, 320])(
    "shows each address as its own characters with nothing between its parts in a window %i px wide",
    async (width) => {
      const addresses = [
        "https://example.com",
        "https://example.com/",
        "https://example.com/abc",
        "https://example.com/abcdefg",
        "https://example.com/abcdefgh",
        // The next five each have a middle narrower than the room a cut one keeps for its ellipsis.
        "https://example.com/items/12345",
        "https://example.com/iiiiiiiiiii",
        "https://example.com/illustration",
        "https://example.com/files/report",
        "https://github.com/pull/123456",
        "https://example.com/search?q=keel&sort=due",
        "https://example.com/docs#install-on-windows",
        "http://localhost:8080/items/12345",
        `${SPOOF}/items/12345`,
        `https://docs.example.com/guides/${"migration/".repeat(8)}backup-and-restore.html`,
      ];
      const links = addresses.map((_, n) => field(`f-${n}`, `Link ${n}`, "url"));
      seed(links, Object.fromEntries(addresses.map((address, n) => [`f-${n}`, stored("url", address)])));
      await setViewport(width, 768);
      await open();
      await expect.element(valueButton(`Link ${addresses.length - 1}`)).toBeInTheDocument();
      await document.fonts.ready;
      await expect.poll(() => addresses.map((_, n) => drawn(`f-${n}`))).toEqual(
        addresses.map((address) => ({ shown: address.replace(/^https:\/\//, ""), padded: [], apart: [], outside: false })),
      );
    },
  );

  it.each(["pointer", "keyboard"])("shows the whole address in its tooltip on %s", async (by) => {
    const address = "https://docs.example.com/projects/keel/guides/migration/steps/backup-and-restore.html";
    seed([link], { "f-link": stored("url", address) });
    await open();
    await expect.element(valueButton("Link")).toBeInTheDocument();
    if (by === "pointer") await valueButton("Link").hover();
    else {
      (openButton().element() as HTMLElement).focus();
      await userEvent.tab({ shift: true });
      await expect.element(valueButton("Link")).toHaveFocus();
    }
    await expect.poll(() => document.querySelector("[data-slot=tooltip-popup]")?.textContent).toBe(address);
  });

  it("opens the held address in the system browser only when the button is clicked", async () => {
    seed([link], { "f-link": stored("url", "https://example.com/spec?a=1") });
    await open();
    const before = window.location.href;
    await expect.element(valueButton("Link")).toHaveTextContent("example.com/spec?a=1");
    await activate("Link");
    await userEvent.keyboard("{Enter}");
    expect(openUrl).not.toHaveBeenCalled();
    await openButton().click();
    expect(openUrl).toHaveBeenCalledExactlyOnceWith("https://example.com/spec?a=1");
    expect(window.location.href).toBe(before);
  });

  it("does not open the old address while an edited one is being saved, and opens the new one after", async () => {
    const core = seed([link], { "f-link": stored("url", "https://example.com/old") });
    const release = holdCommands(core);
    await open();
    await (await activate("Link")).fill("https://example.com/new");
    await openButton().click({ force: true });
    await expect.poll(() => core.calls.filter((call) => call.command === "core_execute")).toHaveLength(1);
    await expect.element(openButton()).toBeDisabled();
    await openButton().click({ force: true });
    expect(openUrl).not.toHaveBeenCalled();
    await expect.element(valueButton("Link")).toHaveTextContent("example.com/new");

    release();
    await expect.poll(() => held(core, "f-link")).toEqual(stored("url", "https://example.com/new"));
    await expect.element(openButton()).toBeEnabled();
    await openButton().click();
    expect(openUrl).toHaveBeenCalledExactlyOnceWith("https://example.com/new");
  });

  it("can open the held address again when the edit of the address was refused", async () => {
    const core = seed([link], { "f-link": stored("url", "https://example.com/old") });
    core.state.refuseNext.set("set_field_value", { kind: "validation", message: BAD_URL });
    await open();
    await (await activate("Link")).fill("example.com");
    await userEvent.keyboard("{Enter}");
    await expect.element(page.getByRole("alert")).toHaveTextContent(BAD_URL);
    await expect.element(openButton()).toBeEnabled();
    await openButton().click();
    expect(openUrl).toHaveBeenCalledExactlyOnceWith("https://example.com/old");
  });

  it("keeps the focus on the open button when a changed address is left with Tab", async () => {
    const core = seed([link], { "f-link": stored("url", "https://example.com/old") });
    const release = holdCommands(core);
    await open();
    await (await activate("Link")).fill("https://example.com/new");
    await userEvent.tab();
    await expect.element(openButton()).toHaveFocus();
    await expect.element(openButton()).toHaveAttribute("aria-disabled", "true");
    await userEvent.keyboard("{Enter}");
    expect(openUrl).not.toHaveBeenCalled();

    release();
    await expect.element(openButton()).toHaveAttribute("aria-disabled", "false");
    await expect.element(openButton()).toHaveFocus();
    await userEvent.keyboard("{Enter}");
    expect(openUrl).toHaveBeenCalledExactlyOnceWith("https://example.com/new");
  });

  it.each(["", "HTTPS://example.com/new"])(
    "moves the focus to the value when the open button goes, after Tab from an address changed to %j",
    async (next) => {
      const core = seed([link], { "f-link": stored("url", "https://example.com/old") });
      const release = holdCommands(core);
      await open();
      await (await activate("Link")).fill(next);
      await userEvent.tab();
      await expect.element(openButton()).toHaveFocus();
      release();
      await expect.element(openButton()).not.toBeInTheDocument();
      await expect.element(valueButton("Link")).toHaveFocus();
    },
  );

  it("shows why the browser could not be opened", async () => {
    seed([link], { "f-link": stored("url", "https://example.com/") });
    vi.mocked(openUrl).mockRejectedValue(new Error("not allowed"));
    await open();
    await openButton().click();
    await expect.element(page.getByRole("alert")).toHaveTextContent("not allowed");
  });

  it("shows the refusal the plugin rejects with, a plain string as Tauri sends it, and can try again", async () => {
    seed([link], { "f-link": stored("url", "https://example.com/") });
    vi.mocked(openUrl).mockRejectedValueOnce("url not allowed on the opener scope");
    await open();
    await openButton().click();
    await expect.element(page.getByRole("alert")).toHaveTextContent("url not allowed on the opener scope");
    await openButton().click();
    await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
    expect(openUrl).toHaveBeenCalledTimes(2);
  });

  it("shows an address the core reads, with an upper-case scheme, as text with no open action", async () => {
    seed([link], { "f-link": stored("url", "HTTPS://example.com/spec") });
    await open();
    await expect.element(valueButton("Link")).toHaveTextContent("HTTPS://example.com/spec");
    expect(document.body.innerText).not.toContain(DOES_NOT_FIT);
    await expect.element(openButton()).not.toBeInTheDocument();
    expect(openUrl).not.toHaveBeenCalled();
  });

  it.each(["http://1.2.3.256/", "http://[not-ip]/", "http://[::1]:8080/x"])(
    "shows %j as the core answers it, which reads it, and offers to open it",
    async (url) => {
      const core = seed([link], { "f-link": stored("url", url) });
      core.state.unreadable.set("i1", []);
      await open();
      // An `http` address is shown with its scheme.
      await expect.element(valueButton("Link")).toHaveTextContent(url);
      expect(document.body.innerText).not.toContain(DOES_NOT_FIT);
      await openButton().click();
      expect(openUrl).toHaveBeenCalledExactlyOnceWith(url);
    },
  );

  it.each(["http://example.com:", "http:example.com", "http://example.com:99999/", "ftp://example.com"])(
    "shows %j as empty with a hint when the core answers that it does not read it",
    async (url) => {
      const core = seed([link], { "f-link": stored("url", url) });
      core.state.unreadable.set("i1", ["f-link"]);
      await open();
      await expect.element(valueButton("Link")).toHaveTextContent("None");
      await expect.element(page.getByText(/does not fit this field's type/)).toBeInTheDocument();
      await expect.element(openButton()).not.toBeInTheDocument();
    },
  );

  it("offers no way to open an address of another scheme", async () => {
    seed([link], { "f-link": stored("url", "javascript:alert(1)") });
    await open();
    await expect.element(valueButton("Link")).toHaveTextContent("None");
    await expect.element(page.getByText(/does not fit this field's type/)).toBeInTheDocument();
    await expect.element(openButton()).not.toBeInTheDocument();
    expect(openUrl).not.toHaveBeenCalled();
  });
});

describe("the border of a value", () => {
  const TRANSPARENT = "rgba(0, 0, 0, 0)";
  const fields = [
    field("f-notes", "Notes", "text"),
    field("f-est", "Estimate", "number"),
    field("f-link", "Link", "url"),
  ];

  /** The border colour of what draws the border of the field `name`: its value button or its input's frame. */
  function borderOf(name: string): string {
    const input = textbox(name).query();
    const frame = input
      ? input.closest("[data-slot=input-control], [data-slot=number-field-group]")
      : valueButton(name).query();
    if (!frame) throw new Error(`no frame around ${name}`);
    return getComputedStyle(frame).borderTopColor;
  }
  const control = (name: string) => (name === "Notes" ? textbox(name) : valueButton(name));

  it.each(["Notes", "Estimate", "Link"])("is transparent for an empty, untouched %s", async (name) => {
    seed(fields);
    await open();
    await expect.element(control(name)).toBeInTheDocument();
    expect(borderOf(name)).toBe(TRANSPARENT);
  });

  it.each(["Notes", "Estimate", "Link"])("is transparent for a filled, untouched %s", async (name) => {
    seed(fields, {
      "f-notes": stored("text", "Needs review"),
      "f-est": stored("number", 8),
      "f-link": stored("url", "https://example.com/spec"),
    });
    await open();
    await expect.element(control(name)).toBeInTheDocument();
    expect(borderOf(name)).toBe(TRANSPARENT);
  });

  it.each([
    ["Notes", "f-notes", "Plain text"],
    ["Estimate", "f-est", "9"],
    ["Link", "f-link", "example.com"],
  ])("is destructive for a %s whose value the core refused", async (name, id, typed) => {
    const core = seed(fields);
    core.state.refuseNext.set("set_field_value", { kind: "validation", message: `refused ${id}` });
    await open();
    const input = name === "Notes" ? textbox(name) : await activate(name);
    await input.fill(typed);
    await userEvent.keyboard("{Enter}");
    await expect.element(page.getByRole("alert")).toHaveTextContent(`refused ${id}`);
    await expect.element(control(name)).toHaveAttribute("aria-invalid", "true");
    await expect.poll(() => borderOf(name)).not.toBe(TRANSPARENT);
  });
});

describe("the left edge of the values", () => {
  const fields = [
    field("f-notes", "Notes", "text"),
    field("f-est", "Estimate", "number"),
    field("f-link", "Link", "url"),
    field("f-due", "Due by", "date"),
    field("f-comp", "Component", "single_select", ["Core"]),
    field("f-labels", "Labels", "multi_select", ["Backend"]),
    field("f-rev", "Reviewer", "person"),
    field("f-bill", "Billable", "checkbox"),
  ];

  /** How far right of its column's edge the value of each row starts. */
  function starts(): Record<string, number> {
    const found: Record<string, number> = {};
    for (const element of document.querySelectorAll<HTMLElement>("[data-field]")) {
      const value = element.querySelector("dd")!;
      const mark = value.querySelector<HTMLElement>("[data-slot=chip], [role=checkbox]");
      const control = mark ?? value.querySelector<HTMLElement>("input:not([aria-hidden]), button")!;
      const style = getComputedStyle(control);
      // A chip and a box are drawn marks; a button or an input starts with its text.
      const inset = mark ? 0 : parseFloat(style.paddingLeft) + parseFloat(style.borderLeftWidth);
      found[element.dataset.field!] = control.getBoundingClientRect().left + inset - value.getBoundingClientRect().left;
    }
    return found;
  }

  const same = Object.fromEntries(fields.map((definition) => [definition.id, 9]));

  it("is one for every empty value", async () => {
    seed(fields);
    await open();
    await expect.poll(starts).toEqual(same);
  });

  it("keeps every value of one line 28 px high", async () => {
    seed(fields);
    await open();
    const heights = () =>
      [...document.querySelectorAll<HTMLElement>("[data-field] dd > *:first-child")].map(
        (value) => value.getBoundingClientRect().height,
      );
    await expect.poll(heights).toEqual(fields.map(() => 28));
  });

  it("is one for every filled value", async () => {
    seed(fields, {
      "f-notes": stored("text", "Remember"),
      "f-est": stored("number", 3),
      "f-link": stored("url", "https://example.com/spec"),
      "f-due": stored("date", "2026-03-10"),
      "f-comp": stored("single_select", opt("f-comp", 1)),
      "f-labels": stored("multi_select", [opt("f-labels", 1)]),
      "f-rev": stored("person", U1),
      "f-bill": stored("checkbox", true),
    });
    await open();
    await expect.poll(starts).toEqual(same);
  });
});

describe("openInBrowser", () => {
  it.each([
    "file:///C:/Windows/System32/calc.exe",
    "javascript:alert(1)",
    "data:text/html,<p>x</p>",
    "C:\\Windows\\System32\\calc.exe",
    "mailto:someone@example.com",
    "keel://open/x",
    "example.com",
    "HTTPS://example.com",
    "Http://example.com",
    "https://exa mple.com",
    "https://example.com/a\u0001b",
    "https://",
    "",
  ])("refuses %j and calls nothing", async (url) => {
    await expect(openInBrowser(url)).rejects.toThrow("Only http and https addresses are opened.");
    expect(openUrl).not.toHaveBeenCalled();
  });

  it.each(["http://example.com", "https://example.com/a/b?c=d#e", "http://1.2.3.256/"])(
    "opens %j",
    async (url) => {
      await openInBrowser(url);
      expect(openUrl).toHaveBeenCalledExactlyOnceWith(url);
    },
  );
});

describe("required fields", () => {
  const owner = { ...field("f-owner", "Owner note", "text"), required: true };

  it("marks a required field and not an optional one", async () => {
    seed([owner, field("f-notes", "Notes", "text")]);
    await open();
    await expect.element(page.getByText("Required", { exact: true })).toBeInTheDocument();
    expect(page.getByText("Required", { exact: true }).elements()).toHaveLength(1);
  });

  it("shows the refusal of the core when the value is cleared, and the old value stays", async () => {
    const core = seed([owner], { "f-owner": stored("text", "Dana") });
    await open();
    const input = page.getByRole("textbox", { name: "Owner note", exact: true });
    await input.fill("");
    await userEvent.keyboard("{Enter}");
    await expect.element(page.getByRole("alert")).toHaveTextContent(REQUIRED("f-owner"));
    await expect.element(input).toHaveValue("Dana");
    expect(held(core, "f-owner")).toEqual(stored("text", "Dana"));
    expect(sent(core)).toEqual([
      { type: "set_field_value", item: "i1", field: "f-owner", value: null },
    ]);
  });

  it("can be edited again after a refusal, and the message goes", async () => {
    const core = seed([owner], { "f-owner": stored("text", "Dana") });
    await open();
    const input = page.getByRole("textbox", { name: "Owner note", exact: true });
    await input.fill("");
    await userEvent.keyboard("{Enter}");
    await expect.element(page.getByRole("alert")).toBeInTheDocument();
    await input.fill("Lee");
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => held(core, "f-owner")).toEqual(stored("text", "Lee"));
    await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
    await expect.element(input).toHaveValue("Lee");
  });
});

describe("a value that is not readable for the field's type", () => {
  it("is shown as empty with a hint, and a new value replaces it", async () => {
    const core = seed([field("f-est", "Estimate", "number")], {
      "f-est": stored("text", "about ten"),
    });
    await open();
    await expect.element(valueButton("Estimate")).toHaveTextContent("None");
    await expect.element(page.getByText(/does not fit this field's type/)).toBeInTheDocument();
    await (await activate("Estimate")).fill("10");
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => held(core, "f-est")).toEqual(stored("number", 10));
    await expect.poll(() => document.body.innerText).not.toContain(DOES_NOT_FIT);
  });

  it("covers a stored form that is not well formed, and an option the field never had", async () => {
    seed(
      [field("f-a", "Alpha", "text"), field("f-b", "Beta", "single_select", ["One"])],
      { "f-a": "just text", "f-b": stored("single_select", opt("f-b", 9)) },
    );
    await open();
    await expect.element(page.getByRole("textbox", { name: "Alpha", exact: true })).toHaveValue("");
    await expect.element(page.getByRole("combobox", { name: "Beta", exact: true })).toHaveTextContent("None");
    expect(page.getByText(/does not fit this field's type/).elements()).toHaveLength(2);
  });

  it("is the core's answer that decides, not the stored value", async () => {
    const core = seed(
      [field("f-a", "Alpha", "text"), field("f-b", "Beta", "text")],
      { "f-a": stored("text", "looks fine"), "f-b": stored("text", "also fine") },
    );
    core.state.unreadable.set("i1", ["f-a"]);
    await open();
    await expect.element(page.getByRole("textbox", { name: "Alpha", exact: true })).toHaveValue("");
    await expect.element(page.getByRole("textbox", { name: "Beta", exact: true })).toHaveValue("also fine");
    expect(page.getByText(/does not fit this field's type/).elements()).toHaveLength(1);
  });
});

describe("the fields of an item opened in the panel of the app", () => {
  it("show their values as one control each and set them through SetFieldValue", async () => {
    const core = seed(
      [field("f-est", "Estimate", "number"), field("f-labels", "Labels", "multi_select", ["Backend", "Docs"])],
      { "f-labels": stored("multi_select", [opt("f-labels", 2)]) },
    );
    await renderApp("/projects/p1/list?item=i1");
    await expect.poll(() => chips("f-labels")).toEqual(["Docs"]);
    await (await activate("Estimate")).fill("5");
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => sent(core)).toEqual([
      { type: "set_field_value", item: "i1", field: "f-est", value: 5 },
    ]);
    await expect.element(valueButton("Estimate")).toHaveTextContent("5");
  });
});

describe("the section's states", () => {
  it("shows a loading state while the fields are read", async () => {
    const core = seed([field("f-notes", "Notes", "text")]);
    let release = () => {};
    core.state.gates.set("list_fields", new Promise<void>((resolve) => (release = resolve)));
    await open();
    await expect.element(page.getByRole("status", { name: "Loading custom fields" })).toBeInTheDocument();
    release();
    await expect.element(page.getByRole("textbox", { name: "Notes", exact: true })).toBeInTheDocument();
    await expect.element(page.getByRole("status", { name: "Loading custom fields" })).not.toBeInTheDocument();
  });

  it("says when no custom field is enabled, and opens the project's settings", async () => {
    seed([]);
    await open();
    await expect
      .element(page.getByText("No custom fields enabled for this project"))
      .toBeInTheDocument();
    await page.getByRole("button", { name: "Open project settings" }).click();
    expect(onOpenProjectSettings).toHaveBeenCalledExactlyOnceWith("p1");
  });

  it("shows the error with a retry, and the fields after it", async () => {
    const core = seed([field("f-notes", "Notes", "text")]);
    core.state.failNextQuery.set("list_fields", { kind: "storage", message: "The index is busy." });
    await open();
    await expect.element(page.getByText("The custom fields could not be loaded")).toBeInTheDocument();
    await expect.element(page.getByText("The index is busy.")).toBeInTheDocument();
    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(page.getByRole("textbox", { name: "Notes", exact: true })).toBeInTheDocument();
    await expect.element(page.getByText("The custom fields could not be loaded")).not.toBeInTheDocument();
  });

  it("lists the fields in the order the core gives them, each with its own editor", async () => {
    seed([
      field("f-a", "Alpha", "text"),
      field("f-b", "Beta", "checkbox"),
      field("f-c", "Gamma", "date"),
    ]);
    await open();
    await expect.element(page.getByRole("textbox", { name: "Alpha", exact: true })).toBeInTheDocument();
    await expect.element(page.getByRole("checkbox", { name: "Beta", exact: true })).toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Gamma", exact: true })).toBeInTheDocument();
    const rows = [...document.querySelectorAll("[data-field]")].map((row) => row.getAttribute("data-field"));
    expect(rows).toEqual(["f-a", "f-b", "f-c"]);
  });
});

describe("the fields in a read-only workspace", () => {
  const fields = [
    field("f-notes", "Notes", "text"),
    field("f-link", "Link", "url"),
    field("f-est", "Estimate", "number"),
    field("f-due", "Due by", "date"),
    field("f-comp", "Component", "single_select", ["Core", "UI"]),
    field("f-labels", "Labels", "multi_select", ["Backend", "Docs"]),
    field("f-rev", "Reviewer", "person"),
    field("f-bill", "Billable", "checkbox"),
  ];
  const values = {
    "f-notes": stored("text", "Remember"),
    "f-link": stored("url", "https://example.com/spec"),
    "f-est": stored("number", 3),
    "f-due": stored("date", "2026-03-10"),
    "f-comp": stored("single_select", opt("f-comp", 1)),
    "f-labels": stored("multi_select", [opt("f-labels", 2)]),
    "f-rev": stored("person", U1),
    "f-bill": stored("checkbox", true),
  };

  it("makes the text input read-only and every other editor disabled, and keeps the values readable", async () => {
    const core = seed(fields, values);
    await open({ readOnly: true });
    const notes = textbox("Notes");
    await expect.element(notes).toHaveValue("Remember");
    await expect.element(notes).toHaveAttribute("readonly");
    await expect.element(valueButton("Link")).toBeDisabled();
    await expect.element(valueButton("Link")).toHaveTextContent("example.com/spec");
    await expect.element(valueButton("Estimate")).toBeDisabled();
    await expect.element(valueButton("Estimate")).toHaveTextContent("3");
    await expect.element(page.getByRole("button", { name: "Due by", exact: true })).toBeDisabled();
    await expect.element(page.getByRole("button", { name: "Due by", exact: true })).toHaveTextContent("Mar 10, 2026");
    await expect.element(combobox("Component")).toBeDisabled();
    await expect.element(combobox("Component")).toHaveTextContent("Core");
    await expect.element(combobox("Labels")).toBeDisabled();
    expect(chips("f-labels")).toEqual(["Docs"]);
    await expect.element(combobox("Reviewer")).toBeDisabled();
    await expect.element(combobox("Reviewer")).toHaveValue("Ada Lovelace");
    await expect.element(page.getByRole("checkbox", { name: "Billable", exact: true })).toBeDisabled();
    await expect.element(page.getByRole("checkbox", { name: "Billable", exact: true })).toBeChecked();
    await expect.element(page.getByRole("button", { name: "Billable actions" })).toBeDisabled();
    expect(sent(core)).toEqual([]);
  });

  it("shows the whole address of a disabled URL value in its tooltip", async () => {
    seed(fields, values);
    await open({ readOnly: true });
    await expect.element(valueButton("Link")).toBeDisabled();
    // The button takes no pointer events, so the pointer reaches the box around it.
    await page.elementLocator(valueButton("Link").element().parentElement!).hover();
    await expect
      .poll(() => document.querySelector("[data-slot=tooltip-popup]")?.textContent)
      .toBe("https://example.com/spec");
  });

  it("sends nothing for a blur or an Enter in a text input", async () => {
    const core = seed(fields, values);
    await open({ readOnly: true });
    await textbox("Notes").click();
    await userEvent.keyboard("{Enter}");
    await userEvent.tab();
    await query({ type: "list_people" });
    expect(sent(core)).toEqual([]);
  });

  it("keeps the link that opens an address enabled, since it writes nothing", async () => {
    seed(fields, values);
    await open({ readOnly: true });
    await expect.element(page.getByRole("button", { name: "Open Link in the browser" })).toBeEnabled();
  });

  it("keeps every editor enabled in a writable workspace", async () => {
    seed(fields, values);
    await open();
    await expect.element(page.getByRole("textbox", { name: "Notes", exact: true })).not.toHaveAttribute("readonly");
    await expect.element(valueButton("Link")).toBeEnabled();
    await expect.element(valueButton("Estimate")).toBeEnabled();
    await expect.element(page.getByRole("button", { name: "Billable actions" })).toBeEnabled();
    await expect.element(page.getByRole("button", { name: "Due by", exact: true })).toBeEnabled();
    await expect.element(page.getByRole("combobox", { name: "Component", exact: true })).toBeEnabled();
    await expect.element(combobox("Labels")).toBeEnabled();
    await expect.element(page.getByRole("combobox", { name: "Reviewer", exact: true })).toBeEnabled();
    await expect.element(page.getByRole("checkbox", { name: "Billable", exact: true })).toBeEnabled();
  });
});
