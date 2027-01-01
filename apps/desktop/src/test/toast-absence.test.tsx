// The toasts are placed by the stylesheet; without it the viewport has no size.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup, render } from "vitest-browser-react";
import { ToastProvider, toastManager } from "@/components/ui/toast";
import { releasePointer } from "./screenshot";
import { expectNeverShown, expectToastClosed } from "./toast-absence";

const TITLE = "Could not undo";
const toast = () => page.getByText(TITLE, { exact: false });
const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/** What a failed assertion of a helper says; null when it passed. */
async function failure(check: Promise<void>): Promise<string | null> {
  return check.then(
    () => null,
    (error: unknown) => (error instanceof Error ? error.message : String(error)),
  );
}

beforeEach(async () => {
  // A hovered toast does not close by itself, and the page keeps the pointer where an earlier
  // file left it. A toast drawn there can count as hovered when the page stalls while it enters.
  await releasePointer();
  await render(
    <ToastProvider>
      <p>The page</p>
    </ToastProvider>,
  );
});

afterEach(async () => {
  toastManager.close();
  await cleanup();
  vi.useRealTimers();
});

describe("the negative locator assertion", () => {
  it("waits for a toast that closes by itself and then passes, so it does not rule the toast out", async () => {
    // On a faked clock a slow step cannot run the toast's timer out before the negative assertion
    // starts. That assertion moves a faked clock on by 50 ms after each failed attempt, so the
    // toast still closes by its own timer while the assertion waits.
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    let closed = false;
    const onClose = () => {
      closed = true;
    };
    toastManager.add({ type: "error", title: TITLE, timeout: 600, onClose });
    await expect.element(toast()).toBeInTheDocument();
    expect(document.body.innerText).toContain(TITLE);
    expect(closed).toBe(false);

    await expect.element(toast()).not.toBeInTheDocument();

    expect(closed).toBe(true);
    expect(document.body.innerText).not.toContain(TITLE);
  });

  it("passes in the tick before the toast it rules out has mounted", async () => {
    toastManager.add({ type: "error", title: TITLE, timeout: 0 });
    expect(toast().elements()).toHaveLength(0);
    await expect.element(toast()).toBeInTheDocument();
  });
});

describe("expectNeverShown", () => {
  it("passes when the text is nowhere on the page", async () => {
    await expectNeverShown(TITLE);
    await expectNeverShown(toast());
  });

  it("fails while a toast with the text is on screen, given as text or as a locator", async () => {
    toastManager.add({ type: "error", title: TITLE, timeout: 0 });
    await expect.element(toast()).toBeInTheDocument();

    expect(await failure(expectNeverShown(TITLE))).toContain(`"${TITLE}" is on the page`);
    expect(await failure(expectNeverShown(toast()))).toContain("is on the page");
  });

  it("fails for a toast that appears while it watches", async () => {
    // The toast and the watch share a faked clock, so a stall cannot end the watch first.
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });
    setTimeout(() => toastManager.add({ type: "error", title: TITLE, timeout: 0 }), 100);
    const watched = failure(expectNeverShown(TITLE, 500));

    await vi.advanceTimersByTimeAsync(500);

    expect(await watched).toContain(`"${TITLE}" is on the page`);
  });
});

describe("expectToastClosed", () => {
  it("fails for a toast that stays", async () => {
    toastManager.add({ type: "error", title: TITLE, timeout: 0 });
    await expect.element(toast()).toBeInTheDocument();

    expect(await failure(expectToastClosed(toast()))).not.toBeNull();
  });

  it("passes for a toast the app closed", async () => {
    const id = toastManager.add({ type: "error", title: TITLE, timeout: 0 });
    await expect.element(toast()).toBeInTheDocument();
    toastManager.close(id);

    await expectToastClosed(toast());
    await sleep(0);
    expect(document.body.innerText).not.toContain(TITLE);
  });
});
