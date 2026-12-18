// The calendar and select popups of the editors are placed by the stylesheet; without it they
// flip between sides while they open, so a click can miss.
import { openUrl } from "@tauri-apps/plugin-opener";
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import type { FieldDef_Serialize, FieldType, JsonValue } from "@/lib/bindings.gen";
import { query } from "@/lib/core";
import { WORKSPACE_INFO_KEY } from "@/lib/use-core";
import { installMatchMedia } from "@/test/match-media";
import { field as plainField, node, PERSON, person, workflow, workspaceInfo } from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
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

/** Opens the panel; `readOnly` has it know the workspace is read-only, as the shell does once it has opened it. */
async function open(options: { readOnly?: boolean } = {}) {
  const { client } = await renderWithCore(
    <ItemDetailPanel
      itemId="i1"
      onClose={() => {}}
      slots={{ customFields: customFieldsSlot({ onOpenProjectSettings }) }}
    />,
  );
  if (options.readOnly) client.setQueryData(WORKSPACE_INFO_KEY, workspaceInfo(true));
}

/** The Enter that confirms a candidate of an input method: the browser marks it as composing. */
function enterWhileComposing(element: Element) {
  element.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", isComposing: true, bubbles: true, cancelable: true }));
}

const sent = (core: Core) => core.commandsOf("set_field_value");
const held = (core: Core, id: string) => core.state.items[0]?.field_values[id];

beforeEach(() => {
  installMatchMedia(false);
  onOpenProjectSettings.mockReset();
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

  it("sets the typed number as a JSON number", async () => {
    const core = seed([estimate]);
    await open();
    const input = page.getByRole("textbox", { name: "Estimate", exact: true });
    await input.fill("12.5");
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => sent(core)).toEqual([
      { type: "set_field_value", item: "i1", field: "f-est", value: 12.5 },
    ]);
    await expect.poll(() => held(core, "f-est")).toEqual(stored("number", 12.5));
  });

  it("keeps focus and sends nothing for an Enter that confirms an input method's candidate", async () => {
    const core = seed([estimate]);
    await open();
    const input = page.getByRole("textbox", { name: "Estimate", exact: true });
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

  it("sets zero, which is a value", async () => {
    const core = seed([estimate]);
    await open();
    await page.getByRole("textbox", { name: "Estimate", exact: true }).fill("0");
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => sent(core)).toEqual([
      { type: "set_field_value", item: "i1", field: "f-est", value: 0 },
    ]);
  });

  it("sets the number a step makes", async () => {
    const core = seed([estimate], { "f-est": stored("number", 8) });
    await open();
    await page.getByRole("button", { name: "Increase Estimate" }).click();
    await expect.poll(() => sent(core)).toEqual([
      { type: "set_field_value", item: "i1", field: "f-est", value: 9 },
    ]);
    await expect.poll(() => held(core, "f-est")).toEqual(stored("number", 9));
  });

  it("clears the value when the input is emptied", async () => {
    const core = seed([estimate], { "f-est": stored("number", 8) });
    await open();
    const input = page.getByRole("textbox", { name: "Estimate", exact: true });
    await expect.element(input).toHaveValue("8");
    await input.fill("");
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => sent(core)).toEqual([
      { type: "set_field_value", item: "i1", field: "f-est", value: null },
    ]);
    await expect.poll(() => held(core, "f-est")).toBeUndefined();
  });

  it("shows the message of the core for a number it refuses and keeps the held one", async () => {
    const core = seed([estimate], { "f-est": stored("number", 8) });
    core.state.refuseNext.set("set_field_value", { kind: "validation", message: NOT_FINITE });
    await open();
    const input = page.getByRole("textbox", { name: "Estimate", exact: true });
    await input.fill("9");
    await userEvent.keyboard("{Enter}");
    await expect.element(page.getByRole("alert")).toHaveTextContent(NOT_FINITE);
    await expect.element(input).toHaveAttribute("aria-invalid", "true");
    await expect.element(input).toHaveValue("8");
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

  it("sets the checked options in the order of the field", async () => {
    const core = seed([labels]);
    await open();
    await page.getByRole("checkbox", { name: "Docs", exact: true }).click();
    await expect.poll(() => sent(core)).toEqual([
      { type: "set_field_value", item: "i1", field: "f-labels", value: [opt("f-labels", 3)] },
    ]);
    await expect.element(page.getByRole("checkbox", { name: "Docs", exact: true })).toBeChecked();
    await page.getByRole("checkbox", { name: "Backend", exact: true }).click();
    await expect.poll(() => sent(core).at(-1)).toEqual({
      type: "set_field_value",
      item: "i1",
      field: "f-labels",
      value: [opt("f-labels", 1), opt("f-labels", 3)],
    });
  });

  it("clears the value when the last option is unchecked", async () => {
    const core = seed([labels], { "f-labels": stored("multi_select", [opt("f-labels", 2)]) });
    await open();
    const frontend = page.getByRole("checkbox", { name: "Frontend", exact: true });
    await expect.element(frontend).toBeChecked();
    await frontend.click();
    await expect.poll(() => sent(core)).toEqual([
      { type: "set_field_value", item: "i1", field: "f-labels", value: null },
    ]);
    await expect.element(frontend).not.toBeChecked();
  });

  it("shows a held option that was deleted as deleted, and removes it", async () => {
    const definition = field("f-labels", "Labels", "multi_select", ["Backend", "Frontend"]);
    definition.options[1]!.tombstone = { deleted_at: 0, deleted_by: PERSON };
    const core = seed([definition], {
      "f-labels": stored("multi_select", [opt("f-labels", 1), opt("f-labels", 2)]),
    });
    await open();
    const gone = page.getByRole("checkbox", { name: "Frontend (deleted)", exact: true });
    await expect.element(gone).toBeChecked();
    await gone.click();
    await expect.poll(() => sent(core)).toEqual([
      { type: "set_field_value", item: "i1", field: "f-labels", value: [opt("f-labels", 1)] },
    ]);
    await expect.element(gone).not.toBeInTheDocument();
  });
});

describe("a person field", () => {
  const reviewer = field("f-rev", "Reviewer", "person");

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

  it("sets true, then false, which is a value of its own", async () => {
    const core = seed([billable]);
    await open();
    const box = page.getByRole("checkbox", { name: "Billable", exact: true });
    await box.click();
    await expect.poll(() => held(core, "f-bill")).toEqual(stored("checkbox", true));
    await expect.element(box).toBeChecked();
    await box.click();
    await expect.poll(() => sent(core)).toEqual([
      { type: "set_field_value", item: "i1", field: "f-bill", value: true },
      { type: "set_field_value", item: "i1", field: "f-bill", value: false },
    ]);
    await expect.poll(() => held(core, "f-bill")).toEqual(stored("checkbox", false));
  });

  it("clears the value, which is not the same as false", async () => {
    const core = seed([billable], { "f-bill": stored("checkbox", false) });
    await open();
    await page.getByRole("button", { name: "Clear Billable" }).click();
    await expect.poll(() => sent(core)).toEqual([
      { type: "set_field_value", item: "i1", field: "f-bill", value: null },
    ]);
    await expect.poll(() => held(core, "f-bill")).toBeUndefined();
    await expect
      .element(page
          .elementLocator(document.querySelector("[data-field=f-bill]")!)
          .getByText("None", { exact: true }))
      .toBeInTheDocument();
  });
});

describe("a URL field", () => {
  const link = field("f-link", "Link", "url");

  it("sets the typed address", async () => {
    const core = seed([link]);
    await open();
    await page.getByRole("textbox", { name: "Link", exact: true }).fill("https://example.com/spec");
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => sent(core)).toEqual([
      { type: "set_field_value", item: "i1", field: "f-link", value: "https://example.com/spec" },
    ]);
    await expect.poll(() => held(core, "f-link")).toEqual(stored("url", "https://example.com/spec"));
  });

  it("clears the address when the input is emptied", async () => {
    const core = seed([link], { "f-link": stored("url", "https://example.com/spec") });
    await open();
    await page.getByRole("textbox", { name: "Link", exact: true }).fill("");
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => sent(core)).toEqual([
      { type: "set_field_value", item: "i1", field: "f-link", value: null },
    ]);
    await expect.poll(() => held(core, "f-link")).toBeUndefined();
    await expect.element(page.getByRole("button", { name: "Open Link in the browser" })).not.toBeInTheDocument();
  });

  it("shows the message of the core for an address it refuses and keeps the held one", async () => {
    const core = seed([link], { "f-link": stored("url", "https://example.com/spec") });
    core.state.refuseNext.set("set_field_value", { kind: "validation", message: BAD_URL });
    await open();
    const input = page.getByRole("textbox", { name: "Link", exact: true });
    await input.fill("example.com");
    await userEvent.keyboard("{Enter}");
    await expect.element(page.getByRole("alert")).toHaveTextContent(BAD_URL);
    await expect.element(input).toHaveAttribute("aria-invalid", "true");
    await expect.element(input).toHaveValue("https://example.com/spec");
    expect(held(core, "f-link")).toEqual(stored("url", "https://example.com/spec"));
  });

  it("opens the held address in the system browser only when the button is clicked", async () => {
    seed([link], { "f-link": stored("url", "https://example.com/spec?a=1") });
    await open();
    const before = window.location.href;
    await expect.element(page.getByRole("textbox", { name: "Link", exact: true })).toHaveValue("https://example.com/spec?a=1");
    expect(openUrl).not.toHaveBeenCalled();
    await page.getByRole("button", { name: "Open Link in the browser" }).click();
    expect(openUrl).toHaveBeenCalledExactlyOnceWith("https://example.com/spec?a=1");
    expect(window.location.href).toBe(before);
  });

  it("does not open the old address while an edited one is being saved, and opens the new one after", async () => {
    const core = seed([link], { "f-link": stored("url", "https://example.com/old") });
    let release: () => void = () => {};
    core.state.commandGates.set(
      "set_field_value",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await open();
    const input = page.getByRole("textbox", { name: "Link", exact: true });
    const button = page.getByRole("button", { name: "Open Link in the browser" });
    await input.fill("https://example.com/new");
    await button.click({ force: true });
    await expect.poll(() => core.calls.filter((call) => call.command === "core_execute")).toHaveLength(1);
    await expect.element(button).toBeDisabled();
    await button.click({ force: true });
    expect(openUrl).not.toHaveBeenCalled();

    core.state.commandGates.delete("set_field_value");
    release();
    await expect.poll(() => held(core, "f-link")).toEqual(stored("url", "https://example.com/new"));
    await expect.element(button).toBeEnabled();
    await button.click();
    expect(openUrl).toHaveBeenCalledExactlyOnceWith("https://example.com/new");
  });

  it("can open the held address again when the edit of the address was refused", async () => {
    const core = seed([link], { "f-link": stored("url", "https://example.com/old") });
    core.state.refuseNext.set("set_field_value", { kind: "validation", message: BAD_URL });
    await open();
    const input = page.getByRole("textbox", { name: "Link", exact: true });
    await input.fill("example.com");
    await userEvent.keyboard("{Enter}");
    await expect.element(page.getByRole("alert")).toHaveTextContent(BAD_URL);
    const button = page.getByRole("button", { name: "Open Link in the browser" });
    await expect.element(button).toBeEnabled();
    await button.click();
    expect(openUrl).toHaveBeenCalledExactlyOnceWith("https://example.com/old");
  });

  it("shows why the browser could not be opened", async () => {
    seed([link], { "f-link": stored("url", "https://example.com/") });
    vi.mocked(openUrl).mockRejectedValue(new Error("not allowed"));
    await open();
    await page.getByRole("button", { name: "Open Link in the browser" }).click();
    await expect.element(page.getByRole("alert")).toHaveTextContent("not allowed");
  });

  it("shows the refusal the plugin rejects with, a plain string as Tauri sends it, and can try again", async () => {
    seed([link], { "f-link": stored("url", "https://example.com/") });
    vi.mocked(openUrl).mockRejectedValueOnce("url not allowed on the opener scope");
    await open();
    const button = page.getByRole("button", { name: "Open Link in the browser" });
    await button.click();
    await expect.element(page.getByRole("alert")).toHaveTextContent("url not allowed on the opener scope");
    await button.click();
    await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
    expect(openUrl).toHaveBeenCalledTimes(2);
  });

  it("shows an address the core reads, with an upper-case scheme, as text with no open action", async () => {
    seed([link], { "f-link": stored("url", "HTTPS://example.com/spec") });
    await open();
    await expect
      .element(page.getByRole("textbox", { name: "Link", exact: true }))
      .toHaveValue("HTTPS://example.com/spec");
    expect(document.body.innerText).not.toContain(DOES_NOT_FIT);
    await expect.element(page.getByRole("button", { name: "Open Link in the browser" })).not.toBeInTheDocument();
    expect(openUrl).not.toHaveBeenCalled();
  });

  it.each(["http://1.2.3.256/", "http://[not-ip]/", "http://[::1]:8080/x"])(
    "shows %j as the core answers it, which reads it, and offers to open it",
    async (url) => {
      const core = seed([link], { "f-link": stored("url", url) });
      core.state.unreadable.set("i1", []);
      await open();
      await expect.element(page.getByRole("textbox", { name: "Link", exact: true })).toHaveValue(url);
      expect(document.body.innerText).not.toContain(DOES_NOT_FIT);
      await page.getByRole("button", { name: "Open Link in the browser" }).click();
      expect(openUrl).toHaveBeenCalledExactlyOnceWith(url);
    },
  );

  it.each(["http://example.com:", "http:example.com", "http://example.com:99999/", "ftp://example.com"])(
    "shows %j as empty with a hint when the core answers that it does not read it",
    async (url) => {
      const core = seed([link], { "f-link": stored("url", url) });
      core.state.unreadable.set("i1", ["f-link"]);
      await open();
      await expect.element(page.getByRole("textbox", { name: "Link", exact: true })).toHaveValue("");
      await expect.element(page.getByText(/does not fit this field's type/)).toBeInTheDocument();
      await expect.element(page.getByRole("button", { name: "Open Link in the browser" })).not.toBeInTheDocument();
    },
  );

  it("offers no way to open an address of another scheme", async () => {
    seed([link], { "f-link": stored("url", "javascript:alert(1)") });
    await open();
    await expect.element(page.getByRole("textbox", { name: "Link", exact: true })).toHaveValue("");
    await expect.element(page.getByText(/does not fit this field's type/)).toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Open Link in the browser" })).not.toBeInTheDocument();
    expect(openUrl).not.toHaveBeenCalled();
  });
});

describe("the border of a field typed in place", () => {
  const TRANSPARENT = "rgba(0, 0, 0, 0)";
  const fields = [
    field("f-notes", "Notes", "text"),
    field("f-est", "Estimate", "number"),
    field("f-link", "Link", "url"),
  ];

  /** The border colour of the frame that draws the border around the input called `name`. */
  function borderOf(name: string): string {
    const input = page.getByRole("textbox", { name, exact: true }).element();
    const frame = input.closest("[data-slot=input-control], [data-slot=number-field-group]");
    if (!frame) throw new Error(`no frame around ${name}`);
    return getComputedStyle(frame).borderTopColor;
  }

  it.each(["Notes", "Estimate", "Link"])("is transparent for an empty, untouched %s", async (name) => {
    seed(fields);
    await open();
    await expect.element(page.getByRole("textbox", { name, exact: true })).toHaveValue("");
    expect(borderOf(name)).toBe(TRANSPARENT);
  });

  it.each(["Notes", "Estimate", "Link"])("is transparent for a filled, untouched %s", async (name) => {
    seed(fields, {
      "f-notes": stored("text", "Needs review"),
      "f-est": stored("number", 8),
      "f-link": stored("url", "https://example.com/spec"),
    });
    await open();
    await expect.element(page.getByRole("textbox", { name, exact: true })).not.toHaveValue("");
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
    await page.getByRole("textbox", { name, exact: true }).fill(typed);
    await userEvent.keyboard("{Enter}");
    await expect.element(page.getByRole("alert")).toHaveTextContent(`refused ${id}`);
    await expect.element(page.getByRole("textbox", { name, exact: true })).toHaveAttribute("aria-invalid", "true");
    await expect.poll(() => borderOf(name)).not.toBe(TRANSPARENT);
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
    const input = page.getByRole("textbox", { name: "Estimate", exact: true });
    await expect.element(input).toHaveValue("");
    await expect.element(page.getByText(/does not fit this field's type/)).toBeInTheDocument();
    await input.fill("10");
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

  it("makes the text and URL inputs read-only and every other editor disabled, and keeps the values readable", async () => {
    const core = seed(fields, values);
    await open({ readOnly: true });
    const notes = page.getByRole("textbox", { name: "Notes", exact: true });
    const link = page.getByRole("textbox", { name: "Link", exact: true });
    const estimate = page.getByRole("textbox", { name: "Estimate", exact: true });
    await expect.element(notes).toHaveValue("Remember");
    await expect.element(link).toHaveValue("https://example.com/spec");
    await expect.element(estimate).toHaveValue("3");
    for (const input of [notes, link]) await expect.element(input).toHaveAttribute("readonly");
    await expect.element(estimate).toBeDisabled();
    await expect.element(page.getByRole("button", { name: "Decrease Estimate" })).toBeDisabled();
    await expect.element(page.getByRole("button", { name: "Increase Estimate" })).toBeDisabled();
    await expect.element(page.getByRole("button", { name: "Due by", exact: true })).toBeDisabled();
    await expect.element(page.getByRole("button", { name: "Due by", exact: true })).toHaveTextContent("Mar 10, 2026");
    await expect.element(page.getByRole("combobox", { name: "Component", exact: true })).toBeDisabled();
    await expect.element(page.getByRole("combobox", { name: "Component", exact: true })).toHaveTextContent("Core");
    await expect.element(page.getByRole("checkbox", { name: "Docs", exact: true })).toBeDisabled();
    await expect.element(page.getByRole("checkbox", { name: "Docs", exact: true })).toBeChecked();
    await expect.element(page.getByRole("combobox", { name: "Reviewer", exact: true })).toBeDisabled();
    await expect.element(page.getByRole("combobox", { name: "Reviewer", exact: true })).toHaveValue("Ada Lovelace");
    await expect.element(page.getByRole("checkbox", { name: "Billable", exact: true })).toBeDisabled();
    await expect.element(page.getByRole("checkbox", { name: "Billable", exact: true })).toBeChecked();
    await expect.element(page.getByRole("button", { name: "Clear Billable" })).toBeDisabled();
    expect(sent(core)).toEqual([]);
  });

  it("sends nothing for a blur or an Enter in a text or URL input", async () => {
    const core = seed(fields, values);
    await open({ readOnly: true });
    await page.getByRole("textbox", { name: "Notes", exact: true }).click();
    await userEvent.keyboard("{Enter}");
    await page.getByRole("textbox", { name: "Link", exact: true }).click();
    await userEvent.keyboard("{Enter}");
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
    await expect.element(page.getByRole("button", { name: "Increase Estimate" })).toBeEnabled();
    await expect.element(page.getByRole("button", { name: "Due by", exact: true })).toBeEnabled();
    await expect.element(page.getByRole("combobox", { name: "Component", exact: true })).toBeEnabled();
    await expect.element(page.getByRole("checkbox", { name: "Docs", exact: true })).toBeEnabled();
    await expect.element(page.getByRole("combobox", { name: "Reviewer", exact: true })).toBeEnabled();
    await expect.element(page.getByRole("checkbox", { name: "Billable", exact: true })).toBeEnabled();
  });
});
