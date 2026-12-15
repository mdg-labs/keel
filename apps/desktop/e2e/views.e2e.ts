import { expect } from "@wdio/globals";
import { type App, startApp } from "./support/app";
import { addTask, createProject } from "./support/flows";
import { find, findAll, inside, waitFor, waitForGone } from "./support/page";

// Flow 3: filter the list, save the view, reopen it from the sidebar. Flow 4: the command palette
// finds an item by its text and by its key, and opens it.
describe("Views and the command palette", () => {
  let app: App;

  before(async () => {
    app = await startApp("views");
  });

  after(async () => {
    await app?.close();
  });

  it("filters the list, saves the filter as a view and reopens it from the sidebar", async () => {
    const { browser } = app;
    await createProject(browser, "Gamma");
    for (const title of ["Alpha one", "Beta two", "Alpha three"]) await addTask(browser, title);

    await (await find(browser, "button", "Filter")).click();
    await (await find(browser, "menuitem", "Title")).click();
    await (await find(browser, "textbox", "Title contains")).setValue("Alpha");
    await (await find(browser, "button", "Apply")).click();

    const filters = inside("list", "Active filters");
    expect(await findAll(browser, "listitem", null, { within: filters })).toHaveLength(1);
    await waitForGone(browser, "row", "Beta two", { partial: true });
    await find(browser, "row", "Alpha one", { partial: true });
    await find(browser, "row", "Alpha three", { partial: true });

    await (await find(browser, "button", "Save view")).click();
    const dialog = inside("dialog", "Save view");
    await (await find(browser, "textbox", "Name", { within: dialog })).setValue("Alpha tasks");
    await (await find(browser, "button", "Save view", { within: dialog })).click();
    await waitForGone(browser, "dialog", "Save view");
    await find(browser, "link", "Alpha tasks");

    // Without the filter the list shows every task again; the saved view brings the filter back.
    await (await find(browser, "button", "Clear filters")).click();
    await find(browser, "row", "Beta two", { partial: true });
    await (await find(browser, "link", "Alpha tasks")).click();
    await waitForGone(browser, "row", "Beta two", { partial: true });
    await find(browser, "row", "Alpha one", { partial: true });
    await find(browser, "row", "Alpha three", { partial: true });
    const restored = inside("list", "Active filters");
    expect(await findAll(browser, "listitem", null, { within: restored })).toHaveLength(1);
  });

  it("finds a task by its text in the command palette and opens it", async () => {
    const { browser } = app;
    await (await find(browser, "button", "Clear filters")).click();
    await browser.keys(["Control", "k"]);
    const palette = inside("dialog", "Command palette");
    await (await find(browser, "combobox", "Search items or run a command", { within: palette })).setValue("Beta");
    await (await find(browser, "option", "Beta two", { partial: true, within: palette })).click();
    await waitForGone(browser, "dialog", "Command palette");

    const panel = inside("dialog", "Item details");
    await waitFor(browser, "the panel to show the task", async () =>
      (await (await find(browser, "textbox", "Title", { within: panel, timeout: 1_000 })).getValue()) === "Beta two",
    );
    await (await find(browser, "button", "Close", { within: panel })).click();
    await waitForGone(browser, "dialog", "Item details");
  });

  it("finds a task by its key in the command palette and opens it", async () => {
    const { browser } = app;
    await browser.keys(["Control", "k"]);
    const palette = inside("dialog", "Command palette");
    await (await find(browser, "combobox", "Search items or run a command", { within: palette })).setValue("gamm-3");
    await (await find(browser, "option", "GAMM-3", { partial: true, within: palette })).click();

    const panel = inside("dialog", "Item details");
    await waitFor(browser, "the panel to show the task", async () =>
      (await (await find(browser, "textbox", "Title", { within: panel, timeout: 1_000 })).getValue()) === "Alpha three",
    );
    expect(await (await find(browser, "button", "Copy key GAMM-3", { within: panel })).isDisplayed()).toBe(true);
  });
});
