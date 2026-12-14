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

  it("moves a card on the board by drag and drop, and the move survives a reload", async () => {
    const run = (command: object) =>
      browser.execute(
        (given) =>
          (window as unknown as { __TAURI_INTERNALS__: TauriInternals }).__TAURI_INTERNALS__.invoke(
            "core_execute",
            { command: given },
          ),
        command,
      ) as Promise<{ created: { type: string; id: string }[] }>;
    const made = await run({ type: "create_project", name: "Drag", key_prefix: "DND" });
    const project = made.created.find((entity) => entity.type === "project")?.id;
    expect(project).toBeTruthy();
    for (const title of ["First", "Second", "Third"]) {
      await run({ type: "create_item", kind: "task", parent: project, title });
    }
    await browser.execute((id) => {
      window.location.hash = `#/projects/${id}/board`;
    }, project);
    const titles = async () =>
      (await $$('[data-slot="board-card"] button')).map((card) => card.getText());
    await browser.waitUntil(async () => (await titles()).length === 3);
    expect(await titles()).toEqual(["First", "Second", "Third"]);

    // Pointer events sent from the page, which the board's drag sensor reads: the third card is
    // picked up and carried onto the first.
    await browser.execute(async () => {
      const pause = () => new Promise((resolve) => setTimeout(resolve, 100));
      const centre = (element: Element) => {
        const rect = element.getBoundingClientRect();
        return { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 };
      };
      const card = (title: string) =>
        [...document.querySelectorAll('[data-slot="board-card"]')].find((element) =>
          element.textContent?.includes(title),
        ) as Element;
      const fire = (target: EventTarget, type: string, at: { x: number; y: number }) =>
        target.dispatchEvent(
          new PointerEvent(type, {
            bubbles: true,
            cancelable: true,
            clientX: at.x,
            clientY: at.y,
            pointerId: 1,
            pointerType: "mouse",
            isPrimary: true,
            button: 0,
            buttons: type === "pointerup" ? 0 : 1,
          }),
        );
      const from = card("Third");
      const start = centre(from);
      const target = centre(card("First"));
      fire(from, "pointerdown", start);
      fire(document, "pointermove", { x: start.x + 8, y: start.y });
      await pause();
      fire(document, "pointermove", target);
      await pause();
      fire(document, "pointerup", target);
    });
    await browser.waitUntil(async () => (await titles()).join() === "Third,First,Second", {
      timeoutMsg: "the dropped card is not first on the board",
    });

    // Reading the board again from the core shows the same order: the move was written.
    await browser.refresh();
    await browser.waitUntil(async () => (await titles()).length === 3);
    expect(await titles()).toEqual(["Third", "First", "Second"]);
  });
});
