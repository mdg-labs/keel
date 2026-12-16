import { describe, expect, it } from "vitest";
import { page } from "vitest/browser";
import { KEEL, WEBSITE } from "@/test/fixtures/workspace";
import {
  expectScreenshot,
  openForScreenshot,
  SCREENSHOT_THEMES,
  settle,
  registerScreenshotHooks,
} from "@/test/screenshot-app";

registerScreenshotHooks();

describe("the list screenshots", () => {
  for (const theme of SCREENSHOT_THEMES) {
    it(`matches the baseline of a populated list in the ${theme} theme`, async () => {
      const { client } = await openForScreenshot(`/projects/${KEEL}/list`, theme);
      await expect.element(page.getByRole("button", { name: "Plan the Gantt prototype", exact: true })).toBeInTheDocument();
      await expect.element(page.getByRole("button", { name: "Triage new reports", exact: true })).toBeInTheDocument();
      await settle(client);
      await expectScreenshot("list-populated", theme);
    });

    it(`matches the baseline of an empty list in the ${theme} theme`, async () => {
      const { client } = await openForScreenshot(`/projects/${WEBSITE}/list`, theme);
      await expect.element(page.getByText("Website", { exact: true }).first()).toBeInTheDocument();
      await settle(client);
      await expectScreenshot("list-empty", theme);
    });
  }
});
