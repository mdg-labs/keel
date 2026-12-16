import { describe, expect, it } from "vitest";
import { page } from "vitest/browser";
import { WORKFLOW } from "@/test/fixtures/workspace";
import {
  expectScreenshot,
  openForScreenshot,
  SCREENSHOT_THEMES,
  settle,
  registerScreenshotHooks,
} from "@/test/screenshot-app";

registerScreenshotHooks();

describe("the workflow editor screenshots", () => {
  for (const theme of SCREENSHOT_THEMES) {
    it(`matches the baseline of a workflow page in the ${theme} theme`, async () => {
      const { client } = await openForScreenshot(`/settings/workflows/${WORKFLOW}`, theme);
      await expect.element(page.getByText("In review", { exact: true }).first()).toBeInTheDocument();
      await settle(client);
      await expectScreenshot("workflow-editor", theme);
    });
  }
});
