import { describe, expect, it } from "vitest";
import { page } from "vitest/browser";
import {
  expectScreenshot,
  openForScreenshot,
  SCREENSHOT_THEMES,
  settle,
  registerScreenshotHooks,
} from "@/test/screenshot-app";

registerScreenshotHooks();

describe("the shell screenshots", () => {
  for (const theme of SCREENSHOT_THEMES) {
    it(`matches the baseline of the sidebar with no project open in the ${theme} theme`, async () => {
      const { client } = await openForScreenshot("/", theme);
      await expect.element(page.getByRole("link", { name: "KEEL Keel", exact: true })).toBeInTheDocument();
      await expect.element(page.getByRole("link", { name: "Open items", exact: true })).toBeInTheDocument();
      await expect.element(page.getByText("No project open", { exact: true })).toBeInTheDocument();
      await settle(client);
      await expectScreenshot("shell", theme);
    });
  }
});
