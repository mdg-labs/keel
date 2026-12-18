import { describe, expect, it, vi } from "vitest";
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

registerScreenshotHooks();

describe("the calendar screenshots", () => {
  for (const [layout, query] of [
    ["month", ""],
    ["week", "?layout=week"],
  ] as const) {
    for (const theme of SCREENSHOT_THEMES) {
      it(`matches the baseline of the ${layout} layout in the ${theme} theme`, async () => {
        const { client } = await openForScreenshot(`/projects/${KEEL}/calendar${query}`, theme);
        await expect
          .element(page.getByRole("button", { name: /^Launch the first release(,|$)/ }).first())
          .toBeInTheDocument();
        await vi.waitFor(() =>
          expect(document.querySelectorAll("[data-slot=calendar-chip]").length).toBeGreaterThan(0),
        );
        await settle(client);
        await expectScreenshot(`calendar-${layout}`, theme);
      });
    }
  }

  // "Write the migration guide" (KEEL-3) starts on 10 June, before "Design the board columns"
  // (KEEL-2) is due on the 12th: its chip carries the mark of a violated dependency.
  for (const theme of SCREENSHOT_THEMES) {
    it(`matches the baseline of the mark of a violated dependency in the ${theme} theme`, async () => {
      const { client } = await openForScreenshot(`/projects/${KEEL}/calendar`, theme, undefined, (shell) => {
        shell.state.dependencies.push(dependency("d1", ITEM.columns, ITEM.guide));
      });
      await vi.waitFor(() =>
        expect(document.querySelectorAll("[data-slot=calendar-chip-violation]").length).toBeGreaterThan(0),
      );
      await settle(client);
      await expectScreenshot("calendar-violation", theme);
    });
  }
});
