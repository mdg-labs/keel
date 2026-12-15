import { page } from "vitest/browser";

/**
 * Sets the viewport and returns once the page has been told: `page.viewport` resolves before the
 * `resize` event of the test's window, which comes with the next frame, a frame that a busy machine
 * delays. A library that cancels on `resize` (@dnd-kit does, for a drag that has begun) would lose
 * the first drag of a test that set a new size just before. A size the window already has sends no
 * event, so nothing is waited for.
 */
export async function setViewport(width: number, height: number): Promise<void> {
  const changes = window.innerWidth !== width || window.innerHeight !== height;
  const resized = changes
    ? new Promise<void>((resolve) => window.addEventListener("resize", () => resolve(), { once: true }))
    : null;
  await page.viewport(width, height);
  await resized;
}
