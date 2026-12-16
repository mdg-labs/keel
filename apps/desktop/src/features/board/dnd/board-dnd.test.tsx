// Cards are dropped on the targets the stylesheet lays out, so the tests fix the viewport.
import { clearMocks } from "@tauri-apps/api/mocks";
import { StrictMode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import type { Condition } from "@/features/filters/ast";
import { openWorkspace } from "@/lib/core";
import { WORKSPACE_INFO_KEY } from "@/lib/use-core";
import { installMatchMedia } from "@/test/match-media";
import {
  field,
  installMockCore,
  node,
  person,
  refuse,
  workflow,
  workspaceInfo,
} from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
import { setViewport } from "@/test/viewport";
import { Board } from "../board";

type Shell = ReturnType<typeof installMockCore>;

const TODO = "s-todo";
const DOING = "s-doing";
const DONE = "s-done";

/** A shell with the project `p1`, a workflow of three statuses without an allow-list, and one person. */
function seed(): Shell {
  const shell = installMockCore();
  const project = node("p1", "project", "KEEL", "Keel");
  project.workflow = "w1";
  shell.state.projects.push(project);
  shell.state.workflows.push(
    workflow("w1", [
      { id: TODO, name: "To do", category: "todo", color: "#6b7280" },
      { id: DOING, name: "In progress", category: "in_progress", color: "#3b82f6" },
      { id: DONE, name: "Done", category: "done", color: "#22c55e" },
    ]),
  );
  shell.state.people.push(person("u1", "Ada Lovelace"));
  return shell;
}

function task(shell: Shell, id: string, status: string) {
  const item = node(id, "task", `KEEL-${id}`, `Card ${id}`);
  item.status = status;
  shell.state.items.push(item);
}

/** The tasks `ids` in `status`, in that order. */
function tasks(shell: Shell, status: string, ids: string[]) {
  for (const id of ids) task(shell, id, status);
}

/** The board under StrictMode, as `main.tsx` mounts the app. */
async function renderBoard(
  options: { pageSize?: number; conditions?: Condition[]; readOnly?: boolean } = {},
) {
  const { client } = await renderWithCore(
    <StrictMode>
      <Board
        conditions={options.conditions}
        onOpenItem={vi.fn()}
        pageSize={options.pageSize}
        projectId="p1"
      />
    </StrictMode>,
  );
  if (options.readOnly) client.setQueryData(WORKSPACE_INFO_KEY, workspaceInfo(true));
  await expect.element(page.getByRole("region", { name: "To do" })).toBeInTheDocument();
  // A lane shows its count once its items have arrived (its skeleton cards wait 200 ms first).
  await expect.poll(() => document.querySelectorAll("header span[aria-label$=' items']").length).toBe(3);
}

function column(name: string) {
  return page.getByRole("region", { name, exact: true });
}

/** The titles of the cards of a column, top to bottom. */
function titles(name: string): string[] {
  const cards = column(name).element().querySelectorAll("[data-slot=board-card] button");
  return [...cards].map((button) => button.textContent ?? "");
}

function card(title: string): HTMLElement {
  const found = page.getByRole("button", { name: title, exact: true }).element() as HTMLElement;
  return found.closest("[data-slot=board-card]") as HTMLElement;
}

type Point = { x: number; y: number };

function centre(element: Element): Point {
  const rect = element.getBoundingClientRect();
  return { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 };
}

/** A point of `element`, `fraction` of its height from the top. */
function within(element: Element, fraction: number): Point {
  const rect = element.getBoundingClientRect();
  return { x: rect.left + rect.width / 2, y: rect.top + rect.height * fraction };
}

function fire(target: EventTarget, type: string, at: Point) {
  target.dispatchEvent(
    new PointerEvent(type, {
      bubbles: true,
      cancelable: true,
      composed: true,
      clientX: at.x,
      clientY: at.y,
      pointerId: 1,
      pointerType: "mouse",
      isPrimary: true,
      button: 0,
      buttons: type === "pointerup" ? 0 : 1,
    }),
  );
}

/** Lets the library measure and render what the last event changed. */
function settle() {
  return new Promise<void>((resolve) => {
    requestAnimationFrame(() => setTimeout(resolve, 40));
  });
}

/**
 * Picks the card up with the pointer and moves it along `path`, one move at a time; the first
 * point is where its centre is carried to. `release` ends with the pointer let go there, and
 * otherwise the card is still in the hand.
 */
async function drag(title: string, path: Point[], release = true) {
  const from = card(title);
  const start = centre(from);
  fire(from, "pointerdown", start);
  // Past the distance that tells a drag from a click.
  fire(document, "pointermove", { x: start.x + 8, y: start.y });
  await settle();
  for (const point of path) {
    fire(document, "pointermove", point);
    await settle();
  }
  if (release) {
    fire(document, "pointerup", path[path.length - 1]);
    await settle();
  }
}

function executed(shell: Shell): unknown[] {
  return shell
    .callsOf("core_execute")
    .map((call) => (call.payload as { command: unknown }).command);
}

/** Holds the calls of `key` until the returned function is called. */
function gate(shell: Shell, key: string) {
  let release: () => void = () => {};
  shell.state.gates.set(
    key,
    new Promise<void>((resolve) => {
      release = resolve;
    }),
  );
  return () => release();
}

beforeEach(async () => {
  installMatchMedia(false);
  window.localStorage.clear();
  await setViewport(1024, 768);
});

afterEach(async () => {
  // A card still in the hand when a test failed would answer the next test's pointer events.
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", code: "Escape", bubbles: true }));
  await cleanup();
  clearMocks();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  window.localStorage.clear();
});

describe("dropping a card in the column it is in", () => {
  async function dropOn(moved: string, over: string) {
    const shell = seed();
    tasks(shell, TODO, ["1", "2", "3", "4"]);
    await renderBoard();
    await drag(moved, [centre(card(over))]);
    return shell;
  }

  it("puts a card at the first place between nothing and the card that was first", async () => {
    const shell = await dropOn("Card 4", "Card 1");
    expect(executed(shell)).toEqual([{ type: "reorder_item", id: "4", between: [null, "1"] }]);
    await expect.poll(() => titles("To do")).toEqual(["Card 4", "Card 1", "Card 2", "Card 3"]);
  });

  it("puts a card at a middle place between the cards now above and below it", async () => {
    const shell = await dropOn("Card 1", "Card 3");
    expect(executed(shell)).toEqual([{ type: "reorder_item", id: "1", between: ["3", "4"] }]);
    await expect.poll(() => titles("To do")).toEqual(["Card 2", "Card 3", "Card 1", "Card 4"]);
  });

  it("puts a card at the last place between the last card and nothing", async () => {
    const shell = await dropOn("Card 1", "Card 4");
    expect(executed(shell)).toEqual([{ type: "reorder_item", id: "1", between: ["4", null] }]);
    await expect.poll(() => titles("To do")).toEqual(["Card 2", "Card 3", "Card 4", "Card 1"]);
  });

  it("sends nothing for a card dropped where it was", async () => {
    const shell = await dropOn("Card 2", "Card 2");
    expect(executed(shell)).toEqual([]);
    expect(titles("To do")).toEqual(["Card 1", "Card 2", "Card 3", "Card 4"]);
  });
});

function countOf(name: string): string | null {
  return (
    column(name).element().querySelector("header span[aria-label$=' items']")?.textContent ?? null
  );
}

/** The point just below the last card of the column the card has been carried into. */
function below(title: string): Point {
  const rect = card(title).getBoundingClientRect();
  return { x: rect.left + rect.width / 2, y: rect.bottom + 30 };
}

describe("dropping a card in another column", () => {
  async function seeded() {
    const shell = seed();
    tasks(shell, TODO, ["1", "2"]);
    tasks(shell, DOING, ["3", "4", "5"]);
    await renderBoard();
    return shell;
  }

  it("sends one batch of the status change and the reorder between the cards now around it", async () => {
    const shell = await seeded();
    await drag("Card 1", [centre(card("Card 4"))]);

    expect(executed(shell)).toEqual([
      {
        type: "batch",
        commands: [
          { type: "set_status", id: "1", status: DOING },
          { type: "reorder_item", id: "1", between: ["3", "4"] },
        ],
      },
    ]);
    await expect.poll(() => titles("In progress")).toEqual(["Card 3", "Card 1", "Card 4", "Card 5"]);
    expect(titles("To do")).toEqual(["Card 2"]);
    expect([countOf("To do"), countOf("In progress")]).toEqual(["1", "4"]);
  });

  it("puts a card at the top of the column between nothing and the card that was first", async () => {
    const shell = await seeded();
    await drag("Card 1", [within(card("Card 3"), 0.1)]);
    expect(executed(shell)).toEqual([
      {
        type: "batch",
        commands: [
          { type: "set_status", id: "1", status: DOING },
          { type: "reorder_item", id: "1", between: [null, "3"] },
        ],
      },
    ]);
    await expect.poll(() => titles("In progress")).toEqual(["Card 1", "Card 3", "Card 4", "Card 5"]);
  });

  it("puts a card at the end of the column between the last card and nothing", async () => {
    const shell = await seeded();
    await drag("Card 1", [within(card("Card 5"), 0.9), below("Card 5")]);
    expect(executed(shell)).toEqual([
      {
        type: "batch",
        commands: [
          { type: "set_status", id: "1", status: DOING },
          { type: "reorder_item", id: "1", between: ["5", null] },
        ],
      },
    ]);
    await expect.poll(() => titles("In progress")).toEqual(["Card 3", "Card 4", "Card 5", "Card 1"]);
  });

  it("takes an empty column as a drop target", async () => {
    const shell = await seeded();
    const done = column("Done").element().querySelector("[data-testid=column-cards]") as Element;
    await drag("Card 1", [centre(done)]);
    expect(executed(shell)).toEqual([
      {
        type: "batch",
        commands: [
          { type: "set_status", id: "1", status: DONE },
          { type: "reorder_item", id: "1", between: [null, null] },
        ],
      },
    ]);
    await expect.poll(() => titles("Done")).toEqual(["Card 1"]);
    expect(titles("To do")).toEqual(["Card 2"]);
  });

  it("sends nothing when the drag is cancelled with Escape", async () => {
    const shell = await seeded();
    await drag("Card 1", [centre(card("Card 4"))], false);
    expect(titles("In progress")).toEqual(["Card 3", "Card 1", "Card 4", "Card 5"]);
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", code: "Escape", bubbles: true }));
    await settle();
    expect(executed(shell)).toEqual([]);
    expect(titles("To do")).toEqual(["Card 1", "Card 2"]);
    expect(titles("In progress")).toEqual(["Card 3", "Card 4", "Card 5"]);
  });
});

/** The card in the hand of the drag: the one the overlay draws, outside every lane. */
function lifted(): HTMLElement | undefined {
  return [...document.querySelectorAll<HTMLElement>("[data-slot=item-card]")].find(
    (element) => !element.closest("[data-slot=board-card]"),
  );
}

describe("a card in the hand", () => {
  it("is lifted with a large faint shadow and a 2 degree tilt, and a dashed outline of its height marks where it will land", async () => {
    const shell = seed();
    tasks(shell, TODO, ["1", "2"]);
    tasks(shell, DOING, ["3"]);
    await renderBoard();
    expect(lifted()).toBeUndefined();
    expect(document.querySelector("[data-slot=card-placeholder]")).toBeNull();
    const resting = card("Card 1").getBoundingClientRect();

    await drag("Card 1", [centre(card("Card 3"))], false);
    const hand = lifted() as HTMLElement;
    expect(hand).toBeDefined();
    expect(getComputedStyle(hand).rotate).toBe("2deg");
    expect(getComputedStyle(hand).boxShadow).not.toBe(getComputedStyle(card("Card 3")).boxShadow);
    expect(getComputedStyle(hand).boxShadow).not.toBe("none");

    // The card is shown in the lane it is over, as a dashed outline as high as the card.
    const placeholders = document.querySelectorAll<HTMLElement>("[data-slot=card-placeholder]");
    expect(placeholders).toHaveLength(1);
    const outline = placeholders[0] as HTMLElement;
    expect(outline.closest("section")?.getAttribute("aria-label")).toBe("In progress");
    expect(getComputedStyle(outline).borderTopStyle).toBe("dashed");
    expect(outline.getBoundingClientRect().height).toBeCloseTo(resting.height, 0);
    expect(outline.closest("[data-slot=board-card]")?.querySelector("[data-slot=item-card]")).not.toBeNull();
    expect(getComputedStyle(outline.parentElement?.firstElementChild as Element).visibility).toBe(
      "hidden",
    );

    fire(document, "pointerup", centre(card("Card 3")));
    await settle();
    expect(lifted()).toBeUndefined();
    expect(document.querySelector("[data-slot=card-placeholder]")).toBeNull();
  });

  it("keeps the marker badge of its item while it is lifted, and in the same line of the card as when it rests", async () => {
    const shell = seed();
    const required = field("f1", "Severity", "text");
    required.required = true;
    shell.state.fields.push(required);
    shell.state.projects[0].enabled_fields = ["f1"];
    tasks(shell, TODO, ["1", "2"]);
    tasks(shell, DOING, ["3"]);
    await renderBoard();
    const badgesIn = (element: Element) =>
      [...element.querySelectorAll("[data-slot=item-card] [data-slot=marker-badges] > *")].map(
        (badge) => badge.textContent,
      );
    await expect.poll(() => badgesIn(card("Card 1"))).toEqual(["Incomplete"]);

    await drag("Card 1", [centre(card("Card 3"))], false);
    const hand = lifted() as HTMLElement;
    expect(hand).toBeDefined();
    expect(badgesIn(hand.parentElement as Element)).toEqual(["Incomplete"]);

    fire(document, "pointerup", centre(card("Card 3")));
    await settle();
    expect(lifted()).toBeUndefined();
  });
});

describe("the columns the workflow does not let a card move into", () => {
  it("are dimmed while a card is dragged, and say why to assistive technology", async () => {
    const shell = seed();
    shell.state.workflows[0].transitions = [[TODO, DOING]];
    tasks(shell, TODO, ["1"]);
    await renderBoard();
    const done = column("Done").element();
    expect(getComputedStyle(done).opacity).toBe("1");
    expect(done.getAttribute("aria-describedby")).toBeNull();

    await drag("Card 1", [centre(card("Card 1"))], false);
    expect(getComputedStyle(done).opacity).toBe("0.5");
    expect(getComputedStyle(column("In progress").element()).opacity).toBe("1");
    const reason = document.getElementById(done.getAttribute("aria-describedby") ?? "");
    expect(reason?.textContent).toBe("The workflow does not allow moving this card to Done.");
    expect(column("In progress").element().getAttribute("aria-describedby")).toBeNull();
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", code: "Escape", bubbles: true }));
    await settle();
    expect(getComputedStyle(done).opacity).toBe("1");
  });

  it("are not droppable while a card is dragged, and a drop on one sends nothing", async () => {
    const shell = seed();
    shell.state.workflows[0].transitions = [
      [TODO, DOING],
      [DOING, DONE],
    ];
    tasks(shell, TODO, ["1", "2"]);
    tasks(shell, DOING, ["3"]);
    await renderBoard();
    const done = column("Done").element();
    expect(done.getAttribute("data-droppable")).toBeNull();

    await drag("Card 1", [centre(card("Card 3"))], false);
    expect(
      ["To do", "In progress", "Done"].map((name) =>
        column(name).element().getAttribute("data-droppable"),
      ),
    ).toEqual(["true", "true", "false"]);

    const body = done.querySelector("[data-testid=column-cards]") as Element;
    fire(document, "pointermove", centre(body));
    await settle();
    // The card is back where it came from while it is over a column that takes no drop.
    expect(titles("To do")).toEqual(["Card 1", "Card 2"]);
    fire(document, "pointerup", centre(body));
    await settle();
    expect(executed(shell)).toEqual([]);
    expect(titles("To do")).toEqual(["Card 1", "Card 2"]);
    expect(titles("Done")).toEqual([]);
    expect(done.getAttribute("data-droppable")).toBeNull();
  });

  it("take a drop in the columns the allow-list does let it move into", async () => {
    const shell = seed();
    shell.state.workflows[0].transitions = [[TODO, DOING]];
    tasks(shell, TODO, ["1"]);
    tasks(shell, DOING, ["3"]);
    await renderBoard();
    await drag("Card 1", [centre(card("Card 3"))]);
    expect(executed(shell)).toHaveLength(1);
    await expect.poll(() => titles("In progress").sort()).toEqual(["Card 1", "Card 3"]);
    expect(titles("To do")).toEqual([]);
  });
});

/** The message of the alert that tells a card could not be moved. */
function alertText(message: string) {
  return page.getByRole("alert").getByText(message, { exact: true });
}

describe("a drop the core refuses", () => {
  const refused = (message: string) =>
    refuse({ kind: "validation", message });

  it("puts the card back in its column and shows the core's message", async () => {
    const shell = seed();
    tasks(shell, TODO, ["1", "2"]);
    tasks(shell, DOING, ["3"]);
    await renderBoard();
    const message = `invalid: the workflow does not allow moving from ${TODO} to ${DOING}`;
    shell.state.failNext.set("core_execute:batch", refused(message));
    await drag("Card 1", [centre(card("Card 3"))]);

    await expect.element(alertText(message)).toBeInTheDocument();
    expect(titles("To do")).toEqual(["Card 1", "Card 2"]);
    expect(titles("In progress")).toEqual(["Card 3"]);
    expect([countOf("To do"), countOf("In progress")]).toEqual(["2", "1"]);
    expect(shell.state.items.map((item) => [item.id, item.status])).toEqual([
      ["1", TODO],
      ["2", TODO],
      ["3", DOING],
    ]);

    await page.getByRole("button", { name: "Dismiss" }).click();
    await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
  });

  it("puts a card back in its place after a reorder is refused", async () => {
    const shell = seed();
    tasks(shell, TODO, ["1", "2", "3"]);
    await renderBoard();
    const message = "invalid: 3 is not another item of the same project";
    shell.state.failNext.set("core_execute:reorder_item", refused(message));
    await drag("Card 1", [centre(card("Card 3"))]);

    await expect.element(alertText(message)).toBeInTheDocument();
    expect(titles("To do")).toEqual(["Card 1", "Card 2", "Card 3"]);
  });

  it("leaves the status as it was when the reorder of the batch is refused", async () => {
    const shell = seed();
    tasks(shell, TODO, ["1"]);
    tasks(shell, DOING, ["3", "4"]);
    await renderBoard();
    await drag("Card 1", [within(card("Card 3"), 0.1)], false);
    // The card the drop is relative to is gone from the project, which the board has not heard of yet.
    shell.state.items.splice(
      shell.state.items.findIndex((item) => item.id === "3"),
      1,
    );
    fire(document, "pointerup", within(card("Card 3"), 0.1));
    await settle();

    await expect
      .element(alertText("invalid: 3 is not another item of the same project"))
      .toBeInTheDocument();
    expect(shell.state.items.find((item) => item.id === "1")?.status).toBe(TODO);
    expect(titles("To do")).toEqual(["Card 1"]);
    expect(titles("In progress")).toEqual(["Card 3", "Card 4"]);
  });
});

describe("a drop that is on its way", () => {
  it("shows the card where it was dropped until the columns are read again, and takes no second drag", async () => {
    const shell = seed();
    tasks(shell, TODO, ["1", "2"]);
    tasks(shell, DOING, ["3"]);
    await renderBoard();
    const releaseCommand = gate(shell, "core_execute:batch");
    await drag("Card 1", [centre(card("Card 3"))]);

    // The core has not answered: the card is in the new column and counted there once.
    expect(titles("To do")).toEqual(["Card 2"]);
    expect(titles("In progress")).toContain("Card 1");
    expect([countOf("To do"), countOf("In progress")]).toEqual(["1", "2"]);
    expect(document.querySelectorAll("[data-slot=board-card]")).toHaveLength(3);

    // A second drag while the first is on its way is not offered, and does nothing.
    expect(card("Card 3").className).not.toContain("cursor-grab");
    await drag("Card 2", [centre(card("Card 3"))]);
    expect(executed(shell)).toHaveLength(1);
    expect(titles("To do")).toEqual(["Card 2"]);

    // The command is answered and the columns are being read again: the card is not free yet.
    const releaseColumns = gate(shell, "core_query:items");
    const asked = shell.callsOf("core_query:items").length;
    releaseCommand();
    await expect.poll(() => shell.callsOf("core_query:items").length).toBeGreaterThan(asked);
    await settle();
    expect(card("Card 3").className).not.toContain("cursor-grab");
    await drag("Card 2", [centre(card("Card 3"))]);
    expect(executed(shell)).toHaveLength(1);
    expect(titles("To do")).toEqual(["Card 2"]);
    expect(titles("In progress")).toContain("Card 1");

    releaseColumns();
    await expect.poll(() => titles("To do")).toEqual(["Card 2"]);
    await expect.poll(() => titles("In progress").sort()).toEqual(["Card 1", "Card 3"]);
    expect([countOf("To do"), countOf("In progress")]).toEqual(["1", "2"]);
    expect(document.querySelectorAll("[data-slot=board-card]")).toHaveLength(3);

    // Free again once the columns have been read.
    await expect
      .poll(() => card("Card 3").className.includes("cursor-grab"))
      .toBe(true);
    await drag("Card 2", [centre(card("Card 3"))]);
    expect(executed(shell)).toHaveLength(2);
  });

  it("is shown in place while the columns refetch under a drag that has not ended", async () => {
    const shell = seed();
    tasks(shell, TODO, ["1", "2"]);
    tasks(shell, DOING, ["3", "4"]);
    await renderBoard();
    await drag("Card 1", [centre(card("Card 4"))], false);
    const placed = titles("In progress");
    expect(placed).toContain("Card 1");

    const before = shell.callsOf("core_query:items").length;
    await shell.emitChange([{ type: "item", id: "3" }]);
    await expect.poll(() => shell.callsOf("core_query:items").length).toBeGreaterThan(before);
    await settle();
    expect(titles("In progress")).toEqual(placed);
    expect(titles("To do")).toEqual(["Card 2"]);

    fire(document, "pointerup", centre(card("Card 4")));
    await settle();
    expect(executed(shell)).toHaveLength(1);
  });
});

describe("a column whose next page is not loaded", () => {
  it("is dropped on between the last loaded card and the first one that is not loaded", async () => {
    const shell = seed();
    tasks(shell, TODO, ["1", "2", "3", "4"]);
    await renderBoard({ pageSize: 2 });
    await expect.element(page.getByRole("button", { name: "Load more" })).toBeInTheDocument();
    await drag("Card 1", [centre(card("Card 2"))]);

    expect(executed(shell)).toEqual([{ type: "reorder_item", id: "1", between: ["2", "3"] }]);
    await expect.poll(() => titles("To do")).toEqual(["Card 2", "Card 1"]);
    await expect.element(page.getByRole("button", { name: "Load more" })).toBeInTheDocument();
  });

  it("asks for the last loaded card and the one after it in one read", async () => {
    const shell = seed();
    tasks(shell, TODO, ["1", "2", "3", "4"]);
    await renderBoard({ pageSize: 2 });
    const asked = shell.callsOf("core_query:items").length;
    await drag("Card 1", [centre(card("Card 2"))]);
    await expect.poll(() => executed(shell)).toHaveLength(1);
    const reads = shell
      .callsOf("core_query:items")
      .slice(asked)
      .map((call) => (call.payload as { query: { page: unknown } }).query.page);
    expect(reads).toContainEqual({ limit: 2, offset: 1 });
  });

  it("refuses a drop at the end of the loaded cards when a loaded card is gone, and sends nothing", async () => {
    const shell = seed();
    tasks(shell, TODO, ["1", "2", "3", "4"]);
    await renderBoard({ pageSize: 2 });
    await drag("Card 1", [centre(card("Card 2"))], false);
    // The last loaded card has left the project, which the board has not heard of yet: the place
    // after two cards is no longer the place after Card 2.
    shell.state.items.splice(
      shell.state.items.findIndex((item) => item.id === "2"),
      1,
    );
    fire(document, "pointerup", centre(card("Card 2")));

    await expect
      .element(alertText("The items have changed since they were loaded. Try again."))
      .toBeInTheDocument();
    expect(executed(shell)).toEqual([]);
    expect(titles("To do")).toEqual(["Card 1", "Card 2"]);
  });

  describe("whose workspace is switched while the card below is read", () => {
    function twoWorkspaces(): Shell {
      const shell = seed();
      shell.state.workspaces.push({
        id: "w2",
        dir: "C:\\data\\workspaces\\w2",
        name: "Other",
        read_only: false,
        problem: null,
      });
      return shell;
    }

    // How the read ends in the workspace that is open after the switch.
    const reads: [string, (shell: Shell) => (() => void) | void][] = [
      ["is answered", () => {}],
      [
        "is refused",
        (shell) => {
          shell.state.failNext.set(
            "core_query:items",
            refuse({ kind: "storage", message: "the index could not be read" }),
          );
        },
      ],
      [
        "finds the column changed",
        (shell) => {
          const at = shell.state.items.findIndex((item) => item.id === "2");
          const [gone] = shell.state.items.splice(at, 1);
          // Put back, so that the next drop has the card it is dropped on.
          return () => shell.state.items.splice(at, 0, gone);
        },
      ],
    ];

    it.each(reads)("sends nothing, shows no error, and takes the next drag when the read %s", async (_name, ending) => {
      const shell = twoWorkspaces();
      tasks(shell, TODO, ["1", "2", "3", "4"]);
      await renderBoard({ pageSize: 2 });
      const asked = shell.callsOf("core_query:items").length;
      const release = gate(shell, "core_query:items");
      await drag("Card 1", [centre(card("Card 2"))]);
      await expect.poll(() => shell.callsOf("core_query:items").length).toBeGreaterThan(asked);
      await openWorkspace("w2");
      const restore = ending(shell);
      release();

      await settle();
      expect(executed(shell)).toEqual([]);
      await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
      await expect.poll(() => titles("To do")).toEqual(["Card 1", "Card 2"]);
      // The drop is not left pending: the next drag is taken.
      restore?.();
      await drag("Card 1", [centre(card("Card 2"))]);
      await expect.poll(() => executed(shell).length).toBeGreaterThan(0);
    });

    it("does not look for the moved card among the filters of the workspace that is open now", async () => {
      const shell = twoWorkspaces();
      tasks(shell, TODO, ["1"]);
      tasks(shell, DOING, ["3"]);
      // The card is hidden by the conditions once it is in In progress.
      await renderBoard({ conditions: [{ field: "status", is: [TODO] }] });
      const release = gate(shell, "core_execute:batch");
      await drag("Card 1", [centre(card("Card 3"))]);
      await expect.poll(() => executed(shell)).toHaveLength(1);
      await openWorkspace("w2");
      release();

      await expect.poll(() => shell.state.items.find((item) => item.id === "1")?.status).toBe(DOING);
      await settle();
      await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
    });
  });

  it("takes a card from another column after the last loaded card", async () => {
    const shell = seed();
    tasks(shell, TODO, ["1", "2", "3", "4"]);
    tasks(shell, DOING, ["5"]);
    await renderBoard({ pageSize: 2 });
    await drag("Card 5", [within(card("Card 2"), 0.9), below("Card 2")]);

    expect(executed(shell)).toEqual([
      {
        type: "batch",
        commands: [
          { type: "set_status", id: "5", status: TODO },
          { type: "reorder_item", id: "5", between: ["2", "3"] },
        ],
      },
    ]);
    // Put right after the last loaded card, the card is not on the first page any more: it is the
    // first card of the next page.
    await expect.poll(() => titles("To do")).toEqual(["Card 1", "Card 2"]);
    expect(countOf("To do")).toBe("5");
    await page.getByRole("button", { name: "Load more" }).click();
    await expect.poll(() => titles("To do")).toEqual(["Card 1", "Card 2", "Card 5", "Card 3"]);
  });

  it("names nothing below the last card once the last page is loaded", async () => {
    const shell = seed();
    tasks(shell, TODO, ["1", "2", "3"]);
    await renderBoard({ pageSize: 2 });
    await page.getByRole("button", { name: "Load more" }).click();
    await expect.poll(() => titles("To do")).toEqual(["Card 1", "Card 2", "Card 3"]);
    await drag("Card 1", [centre(card("Card 3"))]);
    expect(executed(shell)).toEqual([{ type: "reorder_item", id: "1", between: ["3", null] }]);
  });

  describe("whose cards after the loaded ones rank directly after them", () => {
    // The cards 1 to 4 of To do rank one after the other; the card 5 of In progress was created
    // later and ranks after all of them.
    function ranked(): Shell {
      const shell = seed();
      tasks(shell, TODO, ["1", "2", "3", "4"]);
      task(shell, "5", DOING);
      shell.state.items.forEach((item, index) => (item.rank = String(81 + index)));
      return shell;
    }

    it("keeps a card of another column directly after the last loaded card, before the first one that is not", async () => {
      const shell = ranked();
      await renderBoard({ pageSize: 2 });
      await drag("Card 5", [within(card("Card 2"), 0.9), below("Card 2")]);
      await expect.poll(() => executed(shell)).toHaveLength(1);

      await expect.poll(() => countOf("To do")).toBe("5");
      await page.getByRole("button", { name: "Load more" }).click();
      await expect
        .poll(() => titles("To do"))
        .toEqual(["Card 1", "Card 2", "Card 5", "Card 3"]);
      await page.getByRole("button", { name: "Load more" }).click();
      await expect
        .poll(() => titles("To do"))
        .toEqual(["Card 1", "Card 2", "Card 5", "Card 3", "Card 4"]);
    });

    it("keeps a card of the same column directly after the last loaded card, before the first one that is not", async () => {
      const shell = ranked();
      await renderBoard({ pageSize: 2 });
      await drag("Card 1", [centre(card("Card 2"))]);
      await expect.poll(() => executed(shell)).toHaveLength(1);

      await expect.poll(() => titles("To do")).toEqual(["Card 2", "Card 1"]);
      await page.getByRole("button", { name: "Load more" }).click();
      await expect
        .poll(() => titles("To do"))
        .toEqual(["Card 2", "Card 1", "Card 3", "Card 4"]);
    });
  });
});

describe("the instruction for a card", () => {
  const INSTRUCTION =
    "Cards are moved with the pointer. To move one with the keyboard, press Alt with the up or down arrow to move it within its column, or Alt with the left or right arrow to move it to the previous or next column.";

  /** What a screen reader reads after the focused card's name: the element its title button points at. */
  function describedBy(title: string): string | undefined {
    const button = page.getByRole("button", { name: title, exact: true }).element();
    const id = button.getAttribute("aria-describedby");
    return id === null ? undefined : (document.getElementById(id)?.textContent ?? undefined);
  }

  it("is read on the focused card of every column and names the keyboard moves of the board", async () => {
    const shell = seed();
    task(shell, "1", TODO);
    task(shell, "2", DOING);
    task(shell, "3", DONE);
    await renderBoard();
    for (const title of ["Card 1", "Card 2", "Card 3"]) {
      expect(describedBy(title)).toBe(INSTRUCTION);
    }
  });

  it("is not read in a read-only workspace, whose board refuses those keys", async () => {
    const shell = seed();
    tasks(shell, TODO, ["1"]);
    await renderBoard({ readOnly: true });
    const button = page.getByRole("button", { name: "Card 1", exact: true }).element();
    expect(button.hasAttribute("aria-describedby")).toBe(false);
  });
});

describe("a read-only workspace", () => {
  it("does not let a card be dragged", async () => {
    const shell = seed();
    tasks(shell, TODO, ["1", "2"]);
    await renderBoard({ readOnly: true });
    await drag("Card 1", [centre(card("Card 2"))]);
    expect(executed(shell)).toEqual([]);
    expect(titles("To do")).toEqual(["Card 1", "Card 2"]);
    expect(column("To do").element().getAttribute("data-droppable")).toBeNull();
  });
});

describe("a card moved under a filter", () => {
  it("says so when the new status makes the filter hide it", async () => {
    const shell = seed();
    tasks(shell, TODO, ["1"]);
    tasks(shell, DOING, ["3"]);
    await renderBoard({ conditions: [{ field: "status", is: [TODO] }] });
    await drag("Card 1", [centre(card("Card 3"))]);

    await expect
      .element(
        page.getByText("The item you moved does not match the active filters, so it is not shown."),
      )
      .toBeInTheDocument();
    await expect
      .element(page.getByText("The item you added does not match the active filters, so it is not shown."))
      .not.toBeInTheDocument();
  });

  it("says nothing for a card that stays visible, or moves inside its column", async () => {
    const shell = seed();
    tasks(shell, TODO, ["1", "2"]);
    await renderBoard({ conditions: [{ field: "status", is: [TODO] }] });
    await drag("Card 1", [centre(card("Card 2"))]);
    await expect.poll(() => executed(shell)).toHaveLength(1);
    await settle();
    expect(page.getByRole("alert").elements()).toEqual([]);
  });
});

/** The titles of the cards of a column as they are drawn, top to bottom, shifted cards included. */
function drawn(name: string): string[] {
  const cards = [...column(name).element().querySelectorAll("[data-slot=board-card]")];
  return cards
    .sort((a, b) => a.getBoundingClientRect().top - b.getBoundingClientRect().top)
    .map((element) => element.querySelector("button")?.textContent ?? "");
}

/**
 * Picks the card up and carries it to `to` in `steps` small moves, so that the library sees the
 * pointer cross the cards on the way; it is still in the hand afterwards.
 */
async function carry(title: string, to: Point, steps = 12) {
  const from = card(title);
  const start = centre(from);
  fire(from, "pointerdown", start);
  fire(document, "pointermove", { x: start.x + 8, y: start.y });
  await settle();
  for (let step = 1; step <= steps; step += 1) {
    const along = step / steps;
    fire(document, "pointermove", {
      x: start.x + (to.x - start.x) * along,
      y: start.y + (to.y - start.y) * along,
    });
    await settle();
  }
}

/** The cards `ids` of a column as the order shown just before the card is let go, with its neighbours. */
function neighboursIn(order: string[], title: string): [string | null, string | null] {
  const at = order.indexOf(title);
  const id = (entry: string | undefined) => (entry === undefined ? null : entry.replace("Card ", ""));
  return [id(order[at - 1]), id(order[at + 1])];
}

describe("a card carried over the cards of another column in small moves", () => {
  const cases = [
    { over: "Card 5", fraction: 0.25 },
    { over: "Card 5", fraction: 0.75 },
    { over: "Card 6", fraction: 0.25 },
    { over: "Card 7", fraction: 0.75 },
    { over: "Card 8", fraction: 0.25 },
    { over: "Card 8", fraction: 0.75 },
  ];

  for (const { over, fraction } of cases) {
    it(`sends the place it is shown in when let go over the ${fraction < 0.5 ? "upper" : "lower"} half of ${over}`, async () => {
      const shell = seed();
      tasks(shell, TODO, ["1", "2"]);
      tasks(shell, DOING, ["5", "6", "7", "8"]);
      await renderBoard();

      await carry("Card 1", within(card(over), fraction));
      await expect.poll(() => titles("In progress")).toContain("Card 1");
      const shown = titles("In progress");
      expect(shown.filter((title) => title !== "Card 1")).toEqual(["Card 5", "Card 6", "Card 7", "Card 8"]);

      fire(document, "pointerup", within(card(over), fraction));
      await expect.poll(() => executed(shell).length).toBe(1);
      expect(executed(shell)).toEqual([
        {
          type: "batch",
          commands: [
            { type: "set_status", id: "1", status: DOING },
            { type: "reorder_item", id: "1", between: neighboursIn(shown, "Card 1") },
          ],
        },
      ]);
      await expect.poll(() => titles("In progress")).toEqual(shown);
      expect(titles("To do")).toEqual(["Card 2"]);
    });
  }
});

describe("a card carried over the cards of its own column in small moves", () => {
  it("sends the place the cards are drawn in when it is let go", async () => {
    const shell = seed();
    tasks(shell, TODO, ["1", "2", "3", "4"]);
    await renderBoard();
    await carry("Card 1", within(card("Card 3"), 0.75));
    await expect.poll(() => drawn("To do")).toEqual(["Card 2", "Card 3", "Card 1", "Card 4"]);
    const shown = drawn("To do");

    fire(document, "pointerup", within(card("Card 3"), 0.75));
    await expect.poll(() => executed(shell).length).toBe(1);
    expect(executed(shell)).toEqual([
      { type: "reorder_item", id: "1", between: neighboursIn(shown, "Card 1") },
    ]);
    await expect.poll(() => titles("To do")).toEqual(shown);
  });
});
