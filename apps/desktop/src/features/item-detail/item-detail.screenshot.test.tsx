import { describe, expect, it } from "vitest";
import { page } from "vitest/browser";
import { DETAIL_ITEM, KEEL } from "@/test/fixtures/workspace";
import {
  expectScreenshot,
  openForScreenshot,
  SCREENSHOT_THEMES,
  settle,
  registerScreenshotHooks,
} from "@/test/screenshot-app";

registerScreenshotHooks();

describe("the item detail panel screenshots", () => {
  for (const theme of SCREENSHOT_THEMES) {
    it(`matches the baseline of the panel over the list in the ${theme} theme`, async () => {
      const { client } = await openForScreenshot(`/projects/${KEEL}/list?item=${DETAIL_ITEM}`, theme);
      await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Write the migration guide");
      await expect.element(page.getByRole("button", { name: "Assignees: Ada Lovelace, Grace Hopper" })).toBeInTheDocument();
      await expect.element(page.getByText("Docs", { exact: true })).toBeInTheDocument();
      await expect.element(page.getByText("Collect the shortcut list", { exact: true }).first()).toBeInTheDocument();
      // The description is Markdown source in an editor that is loaded on demand.
      await expect.poll(() => document.querySelector(".cm-content")?.textContent ?? "").toContain("Show the **backup** step");
      await settle(client);
      expect(document.querySelector("[data-slot=drawer-popup]")).not.toBeNull();
      await expectScreenshot("item-detail", theme);
    });
  }
});
