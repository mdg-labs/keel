import { describe, expect, it } from "vitest";
import { page } from "vitest/browser";
import { KEEL } from "@/test/fixtures/workspace";
import {
  expectScreenshot,
  openForScreenshot,
  SCREENSHOT_THEMES,
  settle,
  registerScreenshotHooks,
} from "@/test/screenshot-app";

registerScreenshotHooks();

describe("the board screenshots", () => {
  for (const theme of SCREENSHOT_THEMES) {
    it(`matches the baseline of a populated board in the ${theme} theme`, async () => {
      const { client } = await openForScreenshot(`/projects/${KEEL}/board`, theme, { width: 1600, height: 900 });
      await expect.element(page.getByRole("button", { name: "Design the board columns", exact: true })).toBeInTheDocument();
      await expect.element(page.getByRole("button", { name: "Plan the Gantt prototype", exact: true })).toBeInTheDocument();
      await settle(client);
      await expectScreenshot("board-populated", theme);
    });
  }
});
