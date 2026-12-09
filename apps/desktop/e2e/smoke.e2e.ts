import { $, browser, expect } from "@wdio/globals";

type TauriInternals = {
  invoke: (command: string, args: Record<string, unknown>) => Promise<unknown>;
};

describe("Keel desktop app", () => {
  it("opens the main window titled Keel with the app title visible", async () => {
    // Window handles are Tauri window labels. Switching to the main window explicitly also keeps
    // the service from probing window focus through tauri-plugin-wdio, which Keel does not embed.
    await browser.waitUntil(async () => (await browser.getWindowHandles()).includes("main"), {
      timeoutMsg: "the main window did not open",
    });
    await browser.switchToWindow("main");

    // The native window title, read through Tauri's window API inside the running app.
    const windowTitle = await browser.execute(() =>
      (window as unknown as { __TAURI_INTERNALS__: TauriInternals }).__TAURI_INTERNALS__.invoke(
        "plugin:window|title",
        { label: "main" },
      ),
    );
    expect(windowTitle).toBe("Keel");
    await expect(browser).toHaveTitle("Keel");

    const appTitle = $("span=Keel");
    await appTitle.waitForDisplayed();
    await expect(appTitle).toBeDisplayed();
  });
});
