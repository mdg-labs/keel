import { existsSync, readdirSync } from "node:fs";
import path from "node:path";
import { $, browser, expect } from "@wdio/globals";

type TauriInternals = {
  invoke: (command: string, args: Record<string, unknown>) => Promise<unknown>;
};

describe("Keel desktop app", () => {
  it("opens a workspace in the data folder of the run and renders the shell", async () => {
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

    // A first start creates "My workspace": the sidebar names it, and with no project yet the
    // sidebar and the page both show the empty workspace state.
    const sidebar = $('[data-slot="sidebar"]');
    await sidebar.waitForDisplayed();
    await expect(sidebar.$("span=My workspace")).toBeDisplayed();
    await expect(sidebar.$("p=No projects yet")).toBeDisplayed();
    await expect($("div=This workspace is empty")).toBeDisplayed();

    // The app got KEEL_DATA_DIR from the config: its workspace folder is under it.
    const dataDir = process.env.KEEL_E2E_DATA_DIR;
    expect(dataDir).toBeTruthy();
    const workspaces = path.join(dataDir ?? "", "workspaces");
    const folders = readdirSync(workspaces);
    expect(folders).toHaveLength(1);
    expect(existsSync(path.join(workspaces, folders[0] ?? "", "workspace.json"))).toBe(true);
  });
});
