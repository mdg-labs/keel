import { expect } from "vitest";
import type { Locator } from "vitest/browser";

/**
 * `expect.element(locator).not.toBeInTheDocument()` retries until the element is gone, and in
 * browser mode it keeps retrying for as long as the test may run. A toast closes by itself after
 * five seconds, so that assertion passes while the toast it rules out is on screen, after waiting
 * for the toast to leave, and it passes at once when it runs before the toast has mounted (a toast
 * appears a tick after `toastManager.add`). The same holds for anything that mounts when an answer
 * arrives, such as a row of an older search that is shown after a newer one. These helpers do not
 * retry towards success.
 */

/** How long a toast may take to leave after the app closed it: its exit transition, with room. */
const CLOSED_WITHIN_MS = 2000;

/** How long `expectNeverShown` watches; a toast appears a tick after it is added. */
const WATCH_MS = 250;

const INTERVAL_MS = 25;

/**
 * Fails when `target` is on the page at any moment of the next 250 ms: a text that appears in what
 * the user reads (`document.body.innerText`), or an element a locator finds. Use it for a toast
 * that must not appear at all, toast or not.
 */
export async function expectNeverShown(target: string | Locator, watchMs = WATCH_MS): Promise<void> {
  const shown = () =>
    typeof target === "string"
      ? document.body.innerText.includes(target)
      : target.elements().length > 0;
  const label = typeof target === "string" ? JSON.stringify(target) : String(target);
  const until = Date.now() + watchMs;
  do {
    expect(shown(), `${label} is on the page`).toBe(false);
    await new Promise((resolve) => setTimeout(resolve, INTERVAL_MS));
  } while (Date.now() < until);
  expect(shown(), `${label} is on the page`).toBe(false);
}

/**
 * Fails when a toast the app closed is still on screen two seconds later, well before its own
 * five seconds would have removed it.
 */
export async function expectToastClosed(toast: Locator): Promise<void> {
  await expect.element(toast, { timeout: CLOSED_WITHIN_MS }).not.toBeInTheDocument();
}
