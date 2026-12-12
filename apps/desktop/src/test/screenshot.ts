import { server } from "vitest/browser";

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
