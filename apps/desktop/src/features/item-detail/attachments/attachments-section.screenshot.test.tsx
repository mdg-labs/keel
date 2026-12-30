import { describe, expect, it } from "vitest";
import { page } from "vitest/browser";
import type { AttachmentRef } from "@/lib/bindings.gen";
import { ADA, DETAIL_ITEM, GRACE, KEEL, SCREENSHOT_NOW } from "@/test/fixtures/workspace";
import { contentHash } from "@/test/mock-core";
import {
  openForScreenshot,
  registerScreenshotHooks,
  SCREENSHOT_THEMES,
  settle,
} from "@/test/screenshot-app";

registerScreenshotHooks();

const DAY = 24 * 60 * 60 * 1000;

function attachment(name: string, size: number, addedBy: string, daysAgo: number): AttachmentRef {
  return {
    sha256: contentHash(name),
    file_name: name,
    size,
    media_type: "application/octet-stream",
    added_by: addedBy,
    added_at: SCREENSHOT_NOW.getTime() - daysAgo * DAY,
  };
}

/** A file of each kind of row: recent, one with a long name, and one the workspace has lost. */
const ATTACHMENTS = [
  attachment("Migration plan.pdf", 2_400_000, ADA, 1),
  attachment(
    "Screenshot of the board with every column, lane and marker open before the upgrade to the new schema.png",
    812_000,
    GRACE,
    3,
  ),
  attachment("old-shortcuts.csv", 1300, ADA, 5),
];

describe("the attachments section screenshots", () => {
  for (const theme of SCREENSHOT_THEMES) {
    it(`matches the baseline of the list in the ${theme} theme`, async () => {
      const { client } = await openForScreenshot(
        `/projects/${KEEL}/list?item=${DETAIL_ITEM}`,
        theme,
        undefined,
        (shell) => {
          const item = shell.state.items.find((candidate) => candidate.id === DETAIL_ITEM);
          if (item) item.attachments = ATTACHMENTS;
          shell.state.missingContent.add(contentHash("old-shortcuts.csv"));
        },
      );
      await expect.element(page.getByText("File missing from the workspace")).toBeInTheDocument();
      await settle(client);
      const section = document.querySelector("[data-slot=item-attachments]") as HTMLElement;
      expect(section.querySelectorAll("[data-slot=attachment]")).toHaveLength(3);
      await expect.element(page.elementLocator(section)).toMatchScreenshot(`item-detail-attachments-${theme}`);
    });
  }
});
