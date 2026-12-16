import { describe, expect, it } from "vitest";
import { page } from "vitest/browser";
import { PERSON } from "@/test/mock-core";
import { ADA, DOING, GRACE, KEEL, REVIEW } from "@/test/fixtures/workspace";
import {
  expectScreenshot,
  openForScreenshot,
  SCREENSHOT_THEMES,
  settle,
  registerScreenshotHooks,
} from "@/test/screenshot-app";
import type { Condition } from "./ast";
import { toFilterParam } from "./url";

registerScreenshotHooks();

const CONDITIONS: Condition[] = [
  { field: "status", is: [DOING, REVIEW] },
  { field: "assignee", is: [ADA, GRACE, PERSON] },
  { not: true, field: "due", date: { op: "empty" } },
];

describe("the filter bar screenshots", () => {
  for (const theme of SCREENSHOT_THEMES) {
    it(`matches the baseline of a list with three conditions in the ${theme} theme`, async () => {
      const filter = encodeURIComponent(JSON.stringify(toFilterParam(CONDITIONS)));
      const { client } = await openForScreenshot(`/projects/${KEEL}/list?filter=${filter}`, theme);
      await expect.element(page.getByRole("button", { name: "Triage new reports", exact: true })).toBeInTheDocument();
      await settle(client);
      await expectScreenshot("filter-bar", theme);
    });
  }
});
