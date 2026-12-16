import { expect } from "@wdio/globals";
import { type App, startApp } from "./support/app";
import { addTask, createProject, rowShowing } from "./support/flows";
import { find, findAll, inside, waitFor, waitForGone } from "./support/page";

// Flow 2: a task is in its status's column on the board; a move to another column changes its
// status, which the list shows too. Cards are moved by a real pointer drag sent through WebDriver
// actions (press, move past the drag threshold, move onto the target, release).
describe("Board", () => {
  let app: App;

  before(async () => {
    app = await startApp("board");
  });

  after(async () => {
    await app?.close();
  });

  it("shows the task in the column of its status", async () => {
    const { browser } = app;
    await createProject(browser, "Beta");
    await addTask(browser, "Plan the launch");

    await (await find(browser, "link", "Board")).click();
    await find(browser, "button", "Plan the launch", { within: inside("region", "To do") });
    await waitForGone(browser, "button", "Plan the launch", { within: inside("region", "In progress") });
  });

  it("moves the card to another column by dragging it, and the list shows the new status", async () => {
    const { browser } = app;
    const card = await find(browser, "button", "Plan the launch");
    const target = await find(browser, "region", "In progress");
    await browser
      .action("pointer", { parameters: { pointerType: "mouse" } })
      .move({ origin: card })
      .down()
      .move({ origin: card, x: 12, y: 0, duration: 150 })
      .move({ origin: target, duration: 400 })
      .up()
      .perform();

    await find(browser, "button", "Plan the launch", { within: inside("region", "In progress") });
    await waitForGone(browser, "button", "Plan the launch", { within: inside("region", "To do") });

    await (await find(browser, "link", "List")).click();
    await rowShowing(browser, "Plan the launch", "BETA-1", "In progress");
  });

  it("reorders the cards of a column by dragging, and the order survives a reload", async () => {
    const { browser } = app;
    await (await find(browser, "link", "List")).click();
    for (const title of ["First", "Second", "Third"]) await addTask(browser, title);
    await (await find(browser, "link", "Board")).click();

    // The cards of the "To do" column in the order they are shown: its buttons that show a title
    // (the column's add button has only an icon, and the quick add has its own).
    const titles = async () => {
      const names = await Promise.all(
        (await findAll(browser, "button", null, { within: inside("region", "To do") })).map((card) =>
          card.getText(),
        ),
      );
      return names.filter((name) => name !== "" && name !== "Add task");
    };
    await waitFor(browser, "three cards", async () => (await titles()).length === 3);
    expect(await titles()).toEqual(["First", "Second", "Third"]);

    const third = await find(browser, "button", "Third");
    const first = await find(browser, "button", "First");
    await browser
      .action("pointer", { parameters: { pointerType: "mouse" } })
      .move({ origin: third })
      .down()
      .move({ origin: third, x: 0, y: -12, duration: 150 })
      .move({ origin: first, duration: 400 })
      .up()
      .perform();
    await waitFor(browser, "the dropped card to be first", async () => (await titles()).join() === "Third,First,Second");

    // Reading the board again from the core shows the same order: the move was written.
    await browser.refresh();
    await waitFor(browser, "three cards after the reload", async () => (await titles()).length === 3);
    expect(await titles()).toEqual(["Third", "First", "Second"]);
  });
});
