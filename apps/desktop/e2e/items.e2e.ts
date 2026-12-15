import { expect } from "@wdio/globals";
import { type App, startApp } from "./support/app";
import { addTask, createProject, openProject, rowShowing } from "./support/flows";
import { find, inside, waitFor, waitForGone } from "./support/page";

// Flow 1: create and edit, and the data survives a restart of the app. Flow 5: delete and restore.
describe("Items", () => {
  let app: App;

  before(async () => {
    app = await startApp("items");
  });

  after(async () => {
    await app?.close();
  });

  it("creates a project and a task, and edits the task in its panel", async () => {
    const { browser } = app;
    await createProject(browser, "Alpha");
    await addTask(browser, "First task");

    await (await find(browser, "row", "First task", { partial: true })).click();
    const panel = inside("dialog", "Item details");
    const title = await find(browser, "textbox", "Title", { within: panel });
    await title.setValue("Write the docs");
    await browser.keys("Enter");

    await (await find(browser, "combobox", "Status", { within: panel })).click();
    await (await find(browser, "option", "In progress")).click();
    await waitFor(browser, "the status to read In progress", async () =>
      (await (await find(browser, "combobox", "Status", { within: panel })).getText()).includes("In progress"),
    );

    await (await find(browser, "combobox", "Priority", { within: panel })).click();
    await (await find(browser, "option", "High")).click();
    await waitFor(browser, "the priority to read High", async () =>
      (await (await find(browser, "combobox", "Priority", { within: panel })).getText()).includes("High"),
    );

    await (await find(browser, "button", "Close", { within: panel })).click();
    await waitForGone(browser, "dialog", "Item details");
    // The list is read from the core, so its row shows what was stored.
    await rowShowing(browser, "Write the docs", "ALPH-1", "In progress");
  });

  it("finds the project and the edited task again after the app is restarted", async () => {
    // The app is ended and started again on the same data folder: only what the core stored is left.
    await app.restart();
    const { browser } = app;

    await openProject(browser, "ALPH Alpha");
    await rowShowing(browser, "Write the docs", "ALPH-1", "In progress");
    await (await find(browser, "row", "Write the docs", { partial: true })).click();
    const panel = inside("dialog", "Item details");
    expect(await (await find(browser, "textbox", "Title", { within: panel })).getValue()).toBe("Write the docs");
    expect(await (await find(browser, "combobox", "Status", { within: panel })).getText()).toContain("In progress");
    expect(await (await find(browser, "combobox", "Priority", { within: panel })).getText()).toContain("High");
  });

  it("deletes the task, and restores it from the trash", async () => {
    const { browser } = app;
    const panel = inside("dialog", "Item details");
    await (await find(browser, "button", "Item actions", { within: panel })).click();
    await (await find(browser, "menuitem", "Delete", { partial: true })).click();
    const confirm = inside("alertdialog", "Delete ALPH-1 Write the docs?");
    await (await find(browser, "button", "Delete item", { within: confirm })).click();
    await waitForGone(browser, "alertdialog", "Delete ALPH-1 Write the docs?");
    await waitForGone(browser, "dialog", "Item details");
    await waitForGone(browser, "row", "Write the docs", { partial: true });

    await (await find(browser, "link", "Trash")).click();
    const deleted = inside("table", "Deleted items");
    await find(browser, "row", "Write the docs", { partial: true, within: deleted });
    await (await find(browser, "button", "Restore Write the docs", { within: deleted })).click();
    await waitForGone(browser, "row", "Write the docs", { partial: true });

    await openProject(browser, "ALPH Alpha");
    await rowShowing(browser, "Write the docs", "ALPH-1", "In progress");
  });
});
