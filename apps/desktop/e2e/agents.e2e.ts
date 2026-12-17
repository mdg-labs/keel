import { existsSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect } from "@wdio/globals";
import { McpServer, runKeel, runKeelJson } from "./support/agents";
import { type App, startApp } from "./support/app";
import { createProject, openProject, rowShowing } from "./support/flows";
import { find, findAll, inside, waitFor } from "./support/page";

// M3: Claude Code reads and changes tasks through `keel` and `keel-mcp`, as its own identity, and
// the open app shows it. The real app, the real `keel` and the real `keel-mcp` run on one data
// folder, the one of the app this spec started (support/agents.ts refuses any other).
describe("Agents", () => {
  const KEY = "ALPH-1";
  let app: App;
  let mcp: McpServer | undefined;

  type Task = { key: string; title: string; status: { name: string } };
  const cliTask = async () => runKeelJson<Task>(app.dataDir, ["task", "show", KEY]);
  const mcpTask = async () => (mcp as McpServer).call<Task>("get_task", { task: KEY });

  /** Marks the page, so that a later read can tell that it was not loaded anew. */
  const markPage = async () => {
    await app.browser.execute(() => {
      (window as unknown as { __e2eLoaded?: boolean }).__e2eLoaded = true;
    });
  };
  const pageIsMarked = async () =>
    app.browser.execute(() => (window as unknown as { __e2eLoaded?: boolean }).__e2eLoaded === true);

  /** The History tab of the item's panel, with the entries it lists as text. */
  const historyEntries = async (): Promise<string[]> => {
    const panel = inside("dialog", "Item details");
    const items = await findAll(app.browser, "listitem", null, { within: panel });
    return Promise.all(items.map((item) => item.getText()));
  };

  const openHistory = async () => {
    await (await find(app.browser, "row", "Written by the CLI", { partial: true })).click();
    const panel = inside("dialog", "Item details");
    await (await find(app.browser, "tab", "History", { within: panel })).click();
  };

  const expectBothAgentsInHistory = async () => {
    await waitFor(app.browser, "the history to name both agents", async () => {
      const entries = await historyEntries();
      const by = (name: string) => entries.some((entry) => entry.includes(name) && entry.includes("agent"));
      return by("Claude via CLI") && by("Claude via MCP");
    });
  };

  before(async () => {
    app = await startApp("agents");
    await createProject(app.browser, "Alpha");
    mcp = await McpServer.start(app.dataDir);
  });

  after(async () => {
    // The server first, then the app, then the folder: Windows keeps a folder that a process holds.
    try {
      await mcp?.close();
    } finally {
      await app?.close();
    }
  });

  it("refuses to run keel on a folder outside target/e2e, and creates nothing there", async () => {
    // A path of its own that does not exist: nothing else is passed, so no run can reach another folder.
    const outside = path.join(tmpdir(), `keel-e2e-refused-${process.pid}-${Date.now()}`);
    await expect(runKeel(outside, ["workspace", "list"])).rejects.toThrow("refusing to run");
    expect(existsSync(outside)).toBe(false);
  });

  it("shows a task that keel created, without a reload", async () => {
    const { browser } = app;
    await markPage();
    const created = await runKeelJson<{ key: string; changed: boolean }>(app.dataDir, [
      "task",
      "create",
      "Written by the CLI",
      "--project",
      "ALPH",
    ]);
    expect(created).toMatchObject({ key: KEY, changed: true });

    await rowShowing(browser, "Written by the CLI", KEY);
    expect(await pageIsMarked()).toBe(true);
  });

  it("shows the status that a keel-mcp tool set on the row", async () => {
    const { browser } = app;
    const result = await (mcp as McpServer).call<{ changed: boolean }>("set_status", {
      task: KEY,
      status: "In progress",
    });
    expect(result.changed).toBe(true);

    await rowShowing(browser, "Written by the CLI", KEY, "In progress");
    expect(await pageIsMarked()).toBe(true);
  });

  it("names both agents in the history of the task", async () => {
    await openHistory();
    await expectBothAgentsInHistory();
  });

  it("gives keel and keel-mcp the title that was edited in the app", async () => {
    const { browser } = app;
    const panel = inside("dialog", "Item details");
    await (await find(browser, "tab", "Details", { within: panel })).click();
    const title = await find(browser, "textbox", "Title", { within: panel });
    await title.setValue("Edited in the app");
    await browser.keys("Enter");

    await waitFor(browser, "keel to read the title that was edited in the app", async () => {
      return (await cliTask()).title === "Edited in the app";
    });
    expect(await mcpTask()).toMatchObject({ key: KEY, title: "Edited in the app" });
  });

  it("keeps everything after the app is closed and started again", async () => {
    await app.restart();
    const { browser } = app;

    await openProject(browser, "ALPH Alpha");
    await rowShowing(browser, "Edited in the app", KEY, "In progress");
    expect(await cliTask()).toMatchObject({ title: "Edited in the app", status: { name: "In progress" } });
    expect(await mcpTask()).toMatchObject({ title: "Edited in the app", status: { name: "In progress" } });

    await (await find(browser, "row", "Edited in the app", { partial: true })).click();
    const panel = inside("dialog", "Item details");
    expect(await (await find(browser, "textbox", "Title", { within: panel })).getValue()).toBe("Edited in the app");
    await (await find(browser, "tab", "History", { within: panel })).click();
    await expectBothAgentsInHistory();
  });
});
