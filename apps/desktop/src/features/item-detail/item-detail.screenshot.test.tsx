import { describe, expect, it } from "vitest";
import { page } from "vitest/browser";
import type { FieldType, JsonValue } from "@/lib/bindings.gen";
import { ADA, DETAIL_ITEM, KEEL } from "@/test/fixtures/workspace";
import { field, type installMockCore } from "@/test/mock-core";
import {
  expectScreenshot,
  openForScreenshot,
  SCREENSHOT_THEMES,
  settle,
  registerScreenshotHooks,
} from "@/test/screenshot-app";

registerScreenshotHooks();

/** At least one field of each type, its options, and the value, if any, the item of the panel holds for it. */
const FIELDS: [FieldType, string, string[], JsonValue?][] = [
  ["text", "Release note", [], "Ready for review"],
  ["number", "Estimate", [], 12.5],
  ["url", "Specification", [], "https://docs.example.com/projects/keel/guides/migration/backup-and-restore.html"],
  ["date", "Announced on", [], "2026-07-01"],
  ["single_select", "Component", ["Core", "Desktop"], "o1"],
  ["multi_select", "Labels", ["Backend", "Frontend", "Documentation", "Internationalization"], ["o1", "o3", "o4"]],
  ["person", "Reviewer", [], ADA],
  ["checkbox", "Billable", [], true],
  ["checkbox", "Blocked", []],
  ["multi_select", "Platforms", ["Windows"]],
];

/** Puts `FIELDS` in the place of the project's fields, with their values on the item of the panel. */
function addFields(shell: ReturnType<typeof installMockCore>): void {
  const item = shell.state.items.find((candidate) => candidate.id === DETAIL_ITEM)!;
  const definitions = FIELDS.map(([type, name, options, value], at) => {
    const definition = field(`shot-${at}`, name, type, options);
    const optionId = (option: unknown) => `${definition.id}-${String(option)}`;
    if (value !== undefined) {
      const held =
        type === "single_select" ? optionId(value) : type === "multi_select" ? (value as string[]).map(optionId) : value;
      item.field_values[definition.id] = { type, value: held };
    }
    return definition;
  });
  // The mock answers `list_fields` with every field it has, so these are all of them.
  shell.state.fields.splice(0, shell.state.fields.length, ...definitions);
  shell.state.projects.find((project) => project.id === KEEL)!.enabled_fields = definitions.map(
    (definition) => definition.id,
  );
}

describe("the item detail panel screenshots", () => {
  for (const theme of SCREENSHOT_THEMES) {
    it(`matches the baseline of the panel over the list in the ${theme} theme`, async () => {
      const { client } = await openForScreenshot(`/projects/${KEEL}/list?item=${DETAIL_ITEM}`, theme);
      await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Write the migration guide");
      await expect.element(page.getByRole("button", { name: "Assignees: Ada Lovelace, Grace Hopper" })).toBeInTheDocument();
      await expect.element(page.getByText("Docs", { exact: true })).toBeInTheDocument();
      await expect.element(page.getByText("Collect the shortcut list", { exact: true }).first()).toBeInTheDocument();
      // The description is drawn formatted once the editor, which is loaded on demand, is there.
      await expect
        .poll(() => document.querySelector("[data-slot=description-view] strong")?.textContent)
        .toBe("backup");
      await settle(client);
      expect(document.querySelector("[data-slot=drawer-popup]")).not.toBeNull();
      await expectScreenshot("item-detail", theme);
    });
  }

  for (const theme of SCREENSHOT_THEMES) {
    it(`matches the baseline of the custom fields in the ${theme} theme`, async () => {
      const { client } = await openForScreenshot(
        `/projects/${KEEL}/list?item=${DETAIL_ITEM}`,
        theme,
        undefined,
        addFields,
      );
      await expect.element(page.getByRole("button", { name: "Estimate: 12.5" })).toBeInTheDocument();
      await expect.element(page.getByRole("combobox", { name: "Reviewer" })).toHaveValue("Ada Lovelace");
      await settle(client);
      const section = document.querySelector("[data-slot=item-detail-customFields]") as HTMLElement;
      expect(section.querySelectorAll("[data-field]")).toHaveLength(FIELDS.length);
      expect(section.querySelectorAll("[data-slot=chip]")).toHaveLength(3);
      await expect.element(page.elementLocator(section)).toMatchScreenshot(`item-detail-fields-${theme}`);
    });
  }
});
