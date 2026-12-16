import { expect, vi } from "vitest";
import { server, userEvent } from "vitest/browser";

/** The platform the screenshot baselines are recorded and compared on (ADR-0013). */
export const SCREENSHOT_PLATFORM = "linux";

export const SCREENSHOT_SKIP_REASON =
  `Screenshot baselines are per platform and exist for ${SCREENSHOT_PLATFORM} only ` +
  `(this run is on ${server.platform}); record and compare them in CI.`;

/** True on the one platform whose baselines exist; every screenshot test skips elsewhere. */
export const canMatchScreenshots = server.platform === SCREENSHOT_PLATFORM;

/** Resolves once the bundled fonts are loaded, so the glyphs of a screenshot are stable. */
export async function fontsReady() {
  await document.fonts.ready;
}

/**
 * Moves the pointer off the page, so that no element is hovered in the picture. The browser page
 * is shared by the test files of a run and keeps the position the pointer was left at by the
 * clicks and hovers of an earlier file; that position draws the hover state of whatever the
 * screenshot page shows there. The baselines were recorded with no element hovered.
 */
export async function releasePointer(): Promise<void> {
  await userEvent.pointer({ coords: { x: -1, y: -1 } });
  await vi.waitFor(() => {
    expect(document.querySelector(":hover"), "an element is still hovered").toBeNull();
  });
  // Two frames, so that the end of a hover transition is painted.
  await new Promise<void>((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve())));
}
