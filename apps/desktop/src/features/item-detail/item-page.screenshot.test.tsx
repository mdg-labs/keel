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

/** The window with the rail at the right, and one under 1280 px with its rows under the title. */
const WINDOWS = [
  { name: "item-page", size: { width: 1280, height: 800 }, where: "at 1280 px" },
  { name: "item-page-narrow", size: { width: 1024, height: 800 }, where: "at 1024 px" },
];

describe("the item page screenshots", () => {
  for (const { name, size, where } of WINDOWS) {
    for (const theme of SCREENSHOT_THEMES) {
      it(`matches the baseline of the item page ${where} in the ${theme} theme`, async () => {
        const { client } = await openForScreenshot(`/projects/${KEEL}/items/${DETAIL_ITEM}`, theme, size);
        await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Write the migration guide");
        await expect.element(page.getByRole("button", { name: "Assignees: Ada Lovelace, Grace Hopper" })).toBeInTheDocument();
        await expect.element(page.getByText("Docs", { exact: true })).toBeInTheDocument();
        await expect.element(page.getByText("Collect the shortcut list", { exact: true }).first()).toBeInTheDocument();
        // The description is drawn formatted once the editor, which is loaded on demand, is there.
        await expect
          .poll(() => document.querySelector("[data-slot=description-view] strong")?.textContent)
          .toBe("backup");
        await settle(client);
        expect(document.querySelector("[data-slot=item-page]")).not.toBeNull();
        await expectScreenshot(name, theme);
      });
    }
  }
});
