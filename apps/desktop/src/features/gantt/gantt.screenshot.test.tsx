import { describe, expect, it } from "vitest";
import { page } from "vitest/browser";
import { dependency } from "@/features/item-detail/dependencies/test-seed";
import { ITEM, KEEL } from "@/test/fixtures/workspace";
import {
  expectScreenshot,
  openForScreenshot,
  registerScreenshotHooks,
  SCREENSHOT_THEMES,
  settle,
} from "@/test/screenshot-app";
import { untilDrawn } from "./test-support";

registerScreenshotHooks();

describe("the Gantt screenshots", () => {
  for (const theme of SCREENSHOT_THEMES) {
    it(`matches the baseline of a populated chart in the ${theme} theme`, async () => {
      const { client } = await openForScreenshot(`/projects/${KEEL}/gantt`, theme, { width: 1600, height: 900 });
      // The rows and bars of the fixed workspace: an epic with its tasks, a subtask, items with one date and none.
      await untilDrawn(() => {
        expect(document.querySelectorAll(".gantt_grid_data .gantt_row")).toHaveLength(10);
        expect(document.querySelectorAll(".gantt_task_line").length).toBeGreaterThanOrEqual(7);
      });
      await expect.element(page.getByRole("region", { name: "Timeline" })).toBeInTheDocument();
      await settle(client);
      await expectScreenshot("gantt-populated", theme);
    });
  }

  // The same dependency as the calendar's: the row of "Write the migration guide" carries the
  // mark, and the link from "Design the board columns" is drawn red and dashed.
  for (const theme of SCREENSHOT_THEMES) {
    it(`matches the baseline of a row with the mark of a violated dependency in the ${theme} theme`, async () => {
      const { client } = await openForScreenshot(
        `/projects/${KEEL}/gantt`,
        theme,
        { width: 1600, height: 900 },
        (shell) => {
          shell.state.dependencies.push(dependency("d1", ITEM.columns, ITEM.guide));
        },
      );
      await untilDrawn(() => {
        expect(document.querySelectorAll(".gantt_grid_data .gantt_row")).toHaveLength(10);
        expect(document.querySelectorAll(".keel-violation")).toHaveLength(1);
        expect(document.querySelectorAll(".keel-link-violated").length).toBeGreaterThan(0);
      });
      await expect.element(page.getByRole("region", { name: "Timeline" })).toBeInTheDocument();
      await settle(client);
      await expectScreenshot("gantt-violation", theme);
    });
  }
});
