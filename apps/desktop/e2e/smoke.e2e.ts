import { existsSync, readdirSync } from "node:fs";
import path from "node:path";
import { browser, expect } from "@wdio/globals";
import { expectNoCspViolations } from "./support/csp";
import { find, waitFor } from "./support/page";

type TauriInternals = {
  invoke: (command: string, args: Record<string, unknown>) => Promise<unknown>;
};

describe("Keel desktop app", () => {
  after(async () => {
    await expectNoCspViolations(browser);
  });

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

    // A first start creates "My workspace": the sidebar names it, and with no project yet the page
    // shows the empty workspace state.
    await find(browser, "button", "My workspace", { timeout: 30_000 });
    const page = await find(browser, "main", null);
    await waitFor(browser, "the empty workspace state", async () =>
      (await page.getText()).includes("This workspace is empty"),
    );

    // The app got KEEL_DATA_DIR from the config: its workspace folder is under it.
    const dataDir = process.env.KEEL_E2E_DATA_DIR;
    expect(dataDir).toBeTruthy();
    const workspaces = path.join(dataDir ?? "", "workspaces");
    const folders = readdirSync(workspaces);
    expect(folders).toHaveLength(1);
    expect(existsSync(path.join(workspaces, folders[0] ?? "", "workspace.json"))).toBe(true);
  });
});
