import { existsSync } from "node:fs";
import { chromium } from "playwright";

/** Fails the run with the command that installs Chromium, before Playwright reports its own. */
export default function setup() {
  if (!existsSync(chromium.executablePath())) {
    throw new Error(
      "The component tests run in Chromium, which is not installed. " +
        "Install it once with: pnpm exec playwright install chromium",
    );
  }
}
