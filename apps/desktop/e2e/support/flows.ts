import { find, inside, waitFor } from "./page";

// Steps the specs share, done through the interface the way a person does them.

/** Creates a project from the empty workspace's page, and waits for its list to open. */
export async function createProject(browser: WebdriverIO.Browser, name: string): Promise<void> {
  const page = inside("main", null);
  await (await find(browser, "button", "New project", { within: page, timeout: 30_000 })).click();
  const dialog = inside("dialog", "New project");
  await (await find(browser, "textbox", "Name", { within: dialog })).setValue(name);
  await (await find(browser, "button", "Create project", { within: dialog })).click();
  await find(browser, "textbox", "New task title");
}

/** Adds a task to the open project's list through the "Add item" row, and waits for its row. */
export async function addTask(browser: WebdriverIO.Browser, title: string): Promise<void> {
  const field = await find(browser, "textbox", "New task title");
  await field.setValue(title);
  await browser.keys("Enter");
  await find(browser, "row", title, { partial: true });
}

/** The text of a list row, once it shows every one of `parts`. */
export async function rowShowing(
  browser: WebdriverIO.Browser,
  title: string,
  ...parts: string[]
): Promise<void> {
  await waitFor(browser, `the row of "${title}" showing ${parts.join(", ")}`, async () => {
    const text = await (await find(browser, "row", title, { partial: true, timeout: 1_000 })).getText();
    return parts.every((part) => text.includes(part));
  });
}

/** Opens a project from the sidebar by its name, and waits for the list. */
export async function openProject(browser: WebdriverIO.Browser, label: string): Promise<void> {
  await (await find(browser, "link", label)).click();
  await find(browser, "textbox", "New task title");
}
