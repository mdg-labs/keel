import { expect } from "@wdio/globals";
import { runKeel } from "./support/agents";
import { type App, startApp } from "./support/app";
import { cspViolations } from "./support/csp";
import { createProject } from "./support/flows";
import { find, findAll, inside, waitFor, waitForGone } from "./support/page";

// The window's content security policy: what the app does not ship is refused, and every view works
// under it. The app's violations are read when it is closed (support/app.ts).
describe("Content security policy", () => {
  let app: App;

  before(async () => {
    app = await startApp("csp");
    await find(app.browser, "button", "My workspace", { timeout: 30_000 });
  });

  after(async () => {
    await app?.close();
  });

  it("refuses a remote script, stylesheet, image, font and connection, and reports each", async () => {
    const { browser } = app;
    // `.invalid` names resolve nowhere, so nothing leaves the machine with or without the policy.
    await browser.execute(() => {
      const remote = "https://csp-probe.invalid/";
      const script = document.createElement("script");
      script.src = `${remote}probe.js`;
      const stylesheet = document.createElement("link");
      stylesheet.rel = "stylesheet";
      stylesheet.href = `${remote}probe.css`;
      document.head.append(script, stylesheet);
      new Image().src = `${remote}probe.png`;
      new FontFace("probe", `url(${remote}probe.woff2)`).load().catch(() => undefined);
      fetch(`${remote}probe`).catch(() => undefined);
    });
    const expected = "connect-src,font-src,img-src,script-src-elem,style-src-elem";
    let refused = "";
    await waitFor(browser, `refusals of ${expected}`, async () => {
      refused = (await cspViolations(browser)).map((violation) => violation.directive).sort().join();
      return refused === expected;
    });

    // A new document has reported nothing: what is read after this is the app's own doing.
    await browser.refresh();
    await find(browser, "button", "My workspace", { timeout: 30_000 });
    expect(await cspViolations(browser)).toEqual([]);
  });

  it("opens every view of a project, the item's panel and the settings", async () => {
    const { browser } = app;
    await createProject(browser, "Delta");
    // Dated today, so that the calendar and the Gantt chart draw it where they open.
    const now = new Date();
    const today = [now.getFullYear(), now.getMonth() + 1, now.getDate()]
      .map((part) => String(part).padStart(2, "0"))
      .join("-");
    await runKeel(app.dataDir, [
      "task",
      "create",
      "Dated task",
      "--project",
      "DELT",
      "--start-date",
      today,
      "--due-date",
      today,
    ]);
    await find(browser, "row", "Dated task", { partial: true });

    await (await find(browser, "link", "Board")).click();
    await find(browser, "button", "Dated task", { within: inside("region", "To do") });

    await (await find(browser, "link", "Calendar")).click();
    await find(browser, "button", "Dated task", { partial: true, within: inside("grid", "Calendar") });

    await (await find(browser, "link", "Gantt")).click();
    const timeline = inside("region", "Timeline");
    await (await find(browser, "row", "Dated task", { partial: true, within: timeline })).click();

    // The description is edited in CodeMirror, which adds its styles to the page itself; the editor
    // is opened from the rendered view.
    const panel = inside("dialog", "Item details");
    await (await find(browser, "button", "Edit description", { within: panel })).click();
    await browser.keys("**bold**");
    await (await find(browser, "button", "Close", { within: panel })).click();
    await waitForGone(browser, "dialog", "Item details");

    for (const [link, heading] of [
      ["Search", "Search"],
      ["Activity", "Activity"],
      ["Trash", "Trash"],
      ["Settings", "General"],
      ["Workflows", "Workflows"],
      ["Custom fields", "Custom fields"],
      ["People", "People"],
    ] as const) {
      await (await find(browser, "link", link)).click();
      // A settings page names itself twice, in the header bar and in the page.
      await waitFor(browser, `the ${heading} page`, async () =>
        (await findAll(browser, "heading", heading, { partial: true })).length > 0,
      );
    }
  });
});
