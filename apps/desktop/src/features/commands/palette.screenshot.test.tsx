import { describe, expect, it } from "vitest";
import { page, userEvent } from "vitest/browser";
import { KEEL } from "@/test/fixtures/workspace";
import {
  expectScreenshot,
  openForScreenshot,
  SCREENSHOT_THEMES,
  settle,
  registerScreenshotHooks,
} from "@/test/screenshot-app";

registerScreenshotHooks();

describe("the command palette screenshots", () => {
  for (const theme of SCREENSHOT_THEMES) {
    it(`matches the baseline of the palette with a query in the ${theme} theme`, async () => {
      const { client } = await openForScreenshot(`/projects/${KEEL}/list`, theme);
      await expect.element(page.getByRole("button", { name: "Triage new reports", exact: true })).toBeInTheDocument();
      await userEvent.keyboard("{Control>}k{/Control}");
      const input = page.getByRole("combobox", { name: "Search items or run a command" });
      await expect.element(input).toHaveFocus();
      await input.fill("shortcut");
      await expect.element(page.getByRole("option", { name: /Add keyboard shortcuts to the list/ })).toBeInTheDocument();
      expect(document.querySelector("[data-slot=skeleton]")).toBeNull();
      await settle(client, { keepFocus: true });
      await expectScreenshot("palette", theme);
    });
  }
});
