import { describe, expect, it } from "vitest";
import { page } from "vitest/browser";
import { DETAIL_ITEM, ITEM, KEEL } from "@/test/fixtures/workspace";
import {
  openForScreenshot,
  registerScreenshotHooks,
  SCREENSHOT_THEMES,
  settle,
} from "@/test/screenshot-app";
import { dependency } from "./test-seed";

registerScreenshotHooks();

/**
 * The dependencies of the item whose panel the screenshots open (KEEL-3, 10 to 20 June): it
 * depends on KEEL-2 (due 12 June, so the dependency is violated) and blocks KEEL-8 (starts in
 * August: kept) and KEEL-9 (no start date: unscheduled).
 */
const DEPENDENCIES = [
  dependency("d1", ITEM.columns, DETAIL_ITEM),
  dependency("d2", DETAIL_ITEM, ITEM.gantt),
  dependency("d3", DETAIL_ITEM, ITEM.docs),
];

describe("the dependencies section screenshots", () => {
  for (const theme of SCREENSHOT_THEMES) {
    it(`matches the baseline of the section in the ${theme} theme`, async () => {
      const { client, shell } = await openForScreenshot(`/projects/${KEEL}/list?item=${DETAIL_ITEM}`, theme);
      await expect.element(page.getByRole("heading", { name: "Dependencies" })).toBeInTheDocument();
      shell.state.dependencies.push(...DEPENDENCIES);
      await client.invalidateQueries();
      await expect.element(page.getByRole("button", { name: /^Blocks KEEL-9/ })).toBeInTheDocument();
      await settle(client);
      const section = document.querySelector("[data-slot=item-dependencies]") as HTMLElement;
      expect(section.querySelectorAll("[data-slot=dependency]")).toHaveLength(3);
      expect(section.querySelectorAll("[data-slot=dependency-violated]")).toHaveLength(1);
      await expect.element(page.elementLocator(section)).toMatchScreenshot(`item-detail-dependencies-${theme}`);
    });
  }
});
