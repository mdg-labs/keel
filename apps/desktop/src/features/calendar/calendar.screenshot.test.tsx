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

describe("the calendar screenshots", () => {
  for (const [layout, query] of [
    ["month", ""],
    ["week", "?layout=week"],
  ] as const) {
    for (const theme of SCREENSHOT_THEMES) {
      it(`matches the baseline of the ${layout} layout in the ${theme} theme`, async () => {
        const { client } = await openForScreenshot(`/projects/${KEEL}/calendar${query}`, theme);
        await expect
          .element(page.getByRole("button", { name: "Launch the first release", exact: true }).first())
          .toBeInTheDocument();
        await vi.waitFor(() =>
          expect(document.querySelectorAll("[data-slot=calendar-chip]").length).toBeGreaterThan(0),
        );
        await settle(client);
        await expectScreenshot(`calendar-${layout}`, theme);
      });
    }
  }
});
