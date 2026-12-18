import { describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { KEEL } from "@/test/fixtures/workspace";
import {
  expectScreenshot,
  openForScreenshot,
  registerScreenshotHooks,
  SCREENSHOT_THEMES,
  settle,
} from "@/test/screenshot-app";

registerScreenshotHooks();

describe("the Gantt screenshots", () => {
  for (const theme of SCREENSHOT_THEMES) {
    it(`matches the baseline of a populated chart in the ${theme} theme`, async () => {
      const { client } = await openForScreenshot(`/projects/${KEEL}/gantt`, theme, { width: 1600, height: 900 });
      await expect.element(page.getByRole("region", { name: "Timeline" })).toBeInTheDocument();
      // The rows and bars of the fixed workspace: an epic with its tasks, a subtask, items with one date and none.
      await vi.waitFor(() => {
        expect(document.querySelectorAll(".gantt_grid_data .gantt_row")).toHaveLength(10);
        expect(document.querySelectorAll(".gantt_task_line").length).toBeGreaterThanOrEqual(7);
      });
      await settle(client);
      await expectScreenshot("gantt-populated", theme);
    });
  }
});
