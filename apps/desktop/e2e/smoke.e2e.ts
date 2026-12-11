import { existsSync, readdirSync } from "node:fs";
import path from "node:path";
import { $, browser, expect } from "@wdio/globals";

type TauriInternals = {
  invoke: (command: string, args: Record<string, unknown>) => Promise<unknown>;
};

describe("Keel desktop app", () => {
  it("opens a workspace in the data folder of the run and creates a project through the UI", async () => {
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

    // A first start creates "My workspace" for the person "Me".
    const workspaceName = $("h1=My workspace");
    await workspaceName.waitForDisplayed();
    await expect($("p=Working as Me")).toBeDisplayed();

    // The app got KEEL_DATA_DIR from the config: its workspace folder is under it.
    const dataDir = process.env.KEEL_E2E_DATA_DIR;
    expect(dataDir).toBeTruthy();
    const workspaces = path.join(dataDir ?? "", "workspaces");
    const folders = readdirSync(workspaces);
    expect(folders).toHaveLength(1);
    expect(existsSync(path.join(workspaces, folders[0] ?? "", "workspace.json"))).toBe(true);

    await $("input[name=project-name]").waitForDisplayed();
    await $("input[name=project-name]").setValue("Smoke test");
    await $("input[name=project-key]").setValue("SMOKE");
    await $("button=Create project").click();

    const project = $("button=SMOKE Smoke test");
    await project.waitForDisplayed();
    await expect(project).toBeDisplayed();
  });
});
