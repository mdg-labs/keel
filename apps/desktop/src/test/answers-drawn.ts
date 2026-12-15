import type { QueryClient } from "@tanstack/react-query";
import { expect, vi } from "vitest";

/**
 * Waits until every request the client has sent is answered and the answers are drawn. A negative
 * check that rules out what an answer would draw (a badge, a notice, an error) is only a check once
 * this has returned: before it, the answer may still be on its way, and the thing is absent
 * because it has not been drawn yet. The caller has to know that the request has been sent (a
 * recorded call, or something on screen that is asked for by it), since a client that has sent
 * nothing yet is idle too.
 */
export async function answersDrawn(client: QueryClient): Promise<void> {
  await vi.waitFor(() => expect(client.isFetching(), "requests are still in flight").toBe(0), {
    timeout: 4000,
  });
  // Two frames: the cache tells the views, and the views draw on the next one.
  await new Promise<void>((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve())));
}
