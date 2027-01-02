// The lanes and cards are laid out by the stylesheet, and the keys move the focus between them.
import { clearMocks } from "@tauri-apps/api/mocks";
import { StrictMode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { KEYMAP } from "@/features/commands/keymap";
import { renderApp } from "@/features/shell/render-app";
import { openWorkspace } from "@/lib/core";
import { WORKSPACE_INFO_KEY } from "@/lib/use-core";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node, person, refuse, workflow, workspaceInfo } from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
import { Board } from "./board";
import { type BoardCommand, destination } from "./keyboard";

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

/** The tasks `ids` in `status`, in that order, each ranked after the items before it. */
function tasks(shell: Shell, status: string, ids: string[]) {
  for (const id of ids) {
    const item = node(id, "task", `KEEL-${id}`, `Card ${id}`);
    item.status = status;
    item.rank = String(80 + shell.state.items.length);
    shell.state.items.push(item);
  }
}

beforeEach(async () => {
  installMatchMedia(false);
  window.localStorage.clear();
  await page.viewport(1280, 800);
});

afterEach(async () => {
  await cleanup();
  clearMocks();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  window.localStorage.clear();
});

/** The board as the app mounts it, once every lane has its count. */
async function renderBoard(options: { pageSize?: number; readOnly?: boolean } = {}) {
  const onOpenItem = vi.fn();
  const { client } = await renderWithCore(
    <StrictMode>
      <Board onOpenItem={onOpenItem} pageSize={options.pageSize} projectId="p1" />
    </StrictMode>,
  );
  if (options.readOnly) client.setQueryData(WORKSPACE_INFO_KEY, workspaceInfo(true));
  await expect.element(page.getByRole("region", { name: "To do" })).toBeInTheDocument();
  await expect
    .poll(() => document.querySelectorAll("header span[aria-label$=' items']").length)
    .toBe(3);
  return { onOpenItem };
}

function lane(name: string) {
  return page.getByRole("region", { name, exact: true });
}

/** The titles of the cards of a lane, top to bottom. */
function titles(name: string): string[] {
  const cards = lane(name).element().querySelectorAll("[data-slot=board-card] button");
  return [...cards].map((button) => button.textContent ?? "");
}

const title = (name: string) => page.getByRole("button", { name, exact: true });

async function focusCard(name: string) {
  await expect.element(title(name)).toBeInTheDocument();
  (title(name).element() as HTMLElement).focus();
  await expect.poll(focused).toBe(name);
}

/** The title of the card that has the focus, or `null` when the focus is not on a card's title. */
function focused(): string | null {
  const active = document.activeElement;
  return active instanceof HTMLElement && active.matches("[data-slot=item-card] > button")
    ? (active.textContent ?? null)
    : null;
}

/** What the live region says now. */
function announced(): string {
  return page.getByTestId("board-announcer").element().textContent ?? "";
}

function executed(shell: Shell): unknown[] {
  return shell
    .callsOf("core_execute")
    .map((call) => (call.payload as { command: unknown }).command);
}

/** Holds the calls of `key` until the returned function is called. */
function gate(shell: Shell, key: string): () => void {
  let release: () => void = () => {};
  shell.state.gates.set(
    key,
    new Promise<void>((resolve) => {
      release = resolve;
    }),
  );
  return () => release();
}

const alt = (key: string) => `{Alt>}{${key}}{/Alt}`;

/** Lets a key that must do nothing have its chance to. */
const settle = () => new Promise((resolve) => setTimeout(resolve, 150));

describe("where the focus goes", () => {
  const counts = [3, 0, 2];

  it("moves inside a lane, and one lane over to the card at the same place or the last one", () => {
    expect(destination("next-card", 0, 0, counts)).toEqual([0, 1]);
    expect(destination("previous-card", 0, 2, counts)).toEqual([0, 1]);
    expect(destination("next-column", 0, 2, counts)).toEqual([2, 1]);
    expect(destination("previous-column", 2, 1, counts)).toEqual([0, 1]);
  });

  it("passes an empty lane and stops at the ends", () => {
    expect(destination("next-column", 0, 0, counts)).toEqual([2, 0]);
    expect(destination("previous-column", 2, 0, counts)).toEqual([0, 0]);
    expect(destination("next-card", 0, 2, counts)).toBeNull();
    expect(destination("previous-card", 0, 0, counts)).toBeNull();
    expect(destination("next-column", 2, 0, counts)).toBeNull();
    expect(destination("previous-column", 0, 0, counts)).toBeNull();
    expect(destination("next-column", 0, 0, [2, 0, 0])).toBeNull();
  });

  it("asks nothing of a key that is not a movement", () => {
    const moves: BoardCommand[] = ["open", "move-up", "move-down", "move-left", "move-right"];
    for (const command of moves) expect(destination(command, 0, 0, counts)).toBeNull();
  });
});

describe("moving the focus between the cards", () => {
  async function seeded() {
    const shell = seed();
    tasks(shell, TODO, ["1", "2", "3"]);
    tasks(shell, DONE, ["4", "5"]);
    await renderBoard();
    return shell;
  }

  it.each([
    ["{ArrowDown}", "Card 2", "Card 3"],
    ["j", "Card 2", "Card 3"],
    ["{ArrowUp}", "Card 2", "Card 1"],
    ["k", "Card 2", "Card 1"],
    ["{ArrowRight}", "Card 1", "Card 4"],
    ["l", "Card 1", "Card 4"],
    ["{ArrowRight}", "Card 3", "Card 5"],
    ["l", "Card 3", "Card 5"],
    ["{ArrowLeft}", "Card 5", "Card 2"],
    ["h", "Card 5", "Card 2"],
    ["{ArrowLeft}", "Card 4", "Card 1"],
    ["h", "Card 4", "Card 1"],
  ])("%s moves the focus from %s to %s, across the empty lane and the shorter lane", async (key, from, to) => {
    await seeded();
    await focusCard(from);
    await userEvent.keyboard(key);
    await expect.poll(focused).toBe(to);
  });

  it("stays on the first and the last card of a lane, and on the first and the last lane", async () => {
    await seeded();
    await focusCard("Card 1");
    await userEvent.keyboard("{ArrowUp}k{ArrowLeft}h");
    await settle();
    expect(focused()).toBe("Card 1");
    await focusCard("Card 5");
    await userEvent.keyboard("{ArrowDown}j{ArrowRight}l");
    await settle();
    expect(focused()).toBe("Card 5");
  });

  it("scrolls the card it moves to into view", async () => {
    const shell = seed();
    tasks(shell, TODO, Array.from({ length: 30 }, (_, index) => String(index + 1)));
    await renderBoard();
    await focusCard("Card 1");
    await userEvent.keyboard("{ArrowUp}");
    for (let index = 0; index < 29; index += 1) await userEvent.keyboard("j");
    await expect.poll(focused).toBe("Card 30");
    const scroller = lane("To do").element().querySelector("[data-testid=column-cards]") as Element;
    const card = (title("Card 30").element() as HTMLElement).getBoundingClientRect();
    const pane = scroller.getBoundingClientRect();
    expect(card.top).toBeGreaterThanOrEqual(pane.top);
    expect(card.bottom).toBeLessThanOrEqual(pane.bottom);
  });
});

describe("opening a card", () => {
  it("opens the item of the focused card with Enter", async () => {
    const shell = seed();
    tasks(shell, TODO, ["1", "2"]);
    const { onOpenItem } = await renderBoard();
    await focusCard("Card 2");
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => onOpenItem.mock.calls).toEqual([["2"]]);
  });

  it("opens the detail panel of the card on the board's route", async () => {
    const shell = seed();
    tasks(shell, TODO, ["1", "2"]);
    const { router } = await renderApp("/projects/p1/board");
    await focusCard("Card 2");
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => router.state.location.search).toMatchObject({ item: "2" });
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Card 2");
  });
});

describe("reordering a card inside its lane", () => {
  async function seeded() {
    const shell = seed();
    tasks(shell, TODO, ["1", "2", "3", "4"]);
    await renderBoard();
    return shell;
  }

  it.each([
    ["Card 2", "ArrowUp", [null, "1"], ["Card 2", "Card 1", "Card 3", "Card 4"], 1],
    ["Card 3", "ArrowUp", ["1", "2"], ["Card 1", "Card 3", "Card 2", "Card 4"], 2],
    ["Card 2", "ArrowDown", ["3", "4"], ["Card 1", "Card 3", "Card 2", "Card 4"], 3],
    ["Card 3", "ArrowDown", ["4", null], ["Card 1", "Card 2", "Card 4", "Card 3"], 4],
  ])("moves %s with Alt and %s between its new neighbours", async (card, key, between, order, place) => {
    const shell = await seeded();
    await focusCard(card);
    await userEvent.keyboard(alt(key));
    await expect.poll(() => titles("To do")).toEqual(order);
    expect(executed(shell)).toEqual([
      { type: "reorder_item", id: card.replace("Card ", ""), between },
    ]);
    expect(announced()).toBe(
      `${card} moved ${key === "ArrowUp" ? "up" : "down"} to position ${place} in To do.`,
    );
    await expect.poll(focused).toBe(card);
  });

  it("sends nothing and says so for a card that is already first or last", async () => {
    const shell = await seeded();
    await focusCard("Card 1");
    await userEvent.keyboard(alt("ArrowUp"));
    await expect.poll(announced).toBe("Card 1 is already the first in To do.");
    await focusCard("Card 4");
    await userEvent.keyboard(alt("ArrowDown"));
    await expect.poll(announced).toBe("Card 4 is already the last in To do.");
    expect(executed(shell)).toEqual([]);
    expect(titles("To do")).toEqual(["Card 1", "Card 2", "Card 3", "Card 4"]);
  });

  it("puts a card below the loaded cards before the first one that is not loaded", async () => {
    const shell = seed();
    tasks(shell, TODO, ["1", "2", "3", "4"]);
    await renderBoard({ pageSize: 3 });
    await focusCard("Card 2");
    await userEvent.keyboard(alt("ArrowDown"));
    await expect.poll(() => executed(shell)).toEqual([
      { type: "reorder_item", id: "2", between: ["3", "4"] },
    ]);
    await expect.poll(() => titles("To do")).toEqual(["Card 1", "Card 3", "Card 2"]);
    await focusCard("Card 2");
    await userEvent.keyboard(alt("ArrowDown"));
    await expect.poll(announced).toBe("Card 2 is already the last of the loaded cards in To do.");
    expect(executed(shell)).toHaveLength(1);
  });
});

describe("moving a card to the next lane", () => {
  async function seeded(pageSize?: number) {
    const shell = seed();
    tasks(shell, TODO, ["1", "2"]);
    tasks(shell, DOING, ["3", "4", "5"]);
    await renderBoard({ pageSize });
    return shell;
  }

  it("sends the status change and the reorder after the last card, and announces the card and its place", async () => {
    const shell = await seeded();
    await focusCard("Card 1");
    await userEvent.keyboard(alt("ArrowRight"));
    await expect.poll(() => titles("In progress")).toEqual(["Card 3", "Card 4", "Card 5", "Card 1"]);
    expect(executed(shell)).toEqual([
      {
        type: "batch",
        commands: [
          { type: "set_status", id: "1", status: DOING },
          { type: "reorder_item", id: "1", between: ["5", null] },
        ],
      },
    ]);
    expect(titles("To do")).toEqual(["Card 2"]);
    expect(announced()).toBe("Card 1 moved to In progress, as the last card.");
    await expect.poll(focused).toBe("Card 1");
  });

  it("goes left the same way, and the card keeps the focus there", async () => {
    const shell = await seeded();
    await focusCard("Card 4");
    await userEvent.keyboard(alt("ArrowLeft"));
    await expect.poll(() => titles("To do")).toEqual(["Card 1", "Card 2", "Card 4"]);
    expect(executed(shell)).toEqual([
      {
        type: "batch",
        commands: [
          { type: "set_status", id: "4", status: TODO },
          { type: "reorder_item", id: "4", between: ["2", null] },
        ],
      },
    ]);
    expect(announced()).toBe("Card 4 moved to To do, as the last card.");
    await expect.poll(focused).toBe("Card 4");
  });

  it("places the card after the last card of the lane, not after the last one that is loaded", async () => {
    const shell = await seeded(2);
    await focusCard("Card 1");
    await userEvent.keyboard(alt("ArrowRight"));
    await expect.poll(() => executed(shell)).toHaveLength(1);
    expect(executed(shell)).toEqual([
      {
        type: "batch",
        commands: [
          { type: "set_status", id: "1", status: DOING },
          { type: "reorder_item", id: "1", between: ["5", null] },
        ],
      },
    ]);
  });

  it("reads the end of the lane in one query, so a card that leaves it meanwhile cannot misplace the move", async () => {
    const shell = await seeded();
    await focusCard("Card 1");
    const asked = shell.callsOf("core_query:items").length;
    const release = gate(shell, "core_query:items");
    await userEvent.keyboard(alt("ArrowRight"));
    await expect.poll(() => shell.callsOf("core_query:items").length).toBeGreaterThan(asked);
    // The last card of In progress leaves it while the end of the lane is being read.
    const leaving = shell.state.items.find((item) => item.id === "5");
    if (leaving) leaving.status = DONE;
    release();
    await expect.poll(() => executed(shell)).toHaveLength(1);
    expect(executed(shell)).toEqual([
      {
        type: "batch",
        commands: [
          { type: "set_status", id: "1", status: DOING },
          { type: "reorder_item", id: "1", between: ["4", null] },
        ],
      },
    ]);
    // The one read of the end is the lane's cards from the last: the first of them is the card.
    const read = shell.callsOf("core_query:items")[asked].payload as {
      query: { sort: unknown; page: unknown };
    };
    expect(read.query.sort).toEqual([{ key: { type: "rank" }, direction: "descending" }]);
    expect(read.query.page).toEqual({ limit: 1, offset: 0 });
  });

  it("puts a card into an empty lane between nothing and nothing", async () => {
    const shell = await seeded();
    await focusCard("Card 3");
    await userEvent.keyboard(alt("ArrowRight"));
    await expect.poll(() => titles("Done")).toEqual(["Card 3"]);
    expect(executed(shell)).toEqual([
      {
        type: "batch",
        commands: [
          { type: "set_status", id: "3", status: DONE },
          { type: "reorder_item", id: "3", between: [null, null] },
        ],
      },
    ]);
  });

  it("says that there is no lane beyond the first and the last, and sends nothing", async () => {
    const shell = await seeded();
    await focusCard("Card 1");
    await userEvent.keyboard(alt("ArrowLeft"));
    await expect.poll(announced).toBe("Card 1 is already in the first column.");
    expect(executed(shell)).toEqual([]);
  });
});

describe("a move the workflow forbids", () => {
  it("sends nothing, keeps the card where it is and says why", async () => {
    const shell = seed();
    shell.state.workflows[0].transitions = [[TODO, DONE]];
    tasks(shell, TODO, ["1", "2"]);
    await renderBoard();
    await focusCard("Card 1");
    await userEvent.keyboard(alt("ArrowRight"));
    await expect
      .poll(announced)
      .toBe(
        "Card 1 cannot move to In progress: the workflow does not allow it. It stays in To do.",
      );
    expect(executed(shell)).toEqual([]);
    expect(titles("To do")).toEqual(["Card 1", "Card 2"]);
    expect(titles("In progress")).toEqual([]);
    expect(focused()).toBe("Card 1");
  });

  it("moves into the lane next to it when the allow-list names that one", async () => {
    const shell = seed();
    shell.state.workflows[0].transitions = [[TODO, DOING]];
    tasks(shell, TODO, ["1"]);
    await renderBoard();
    await focusCard("Card 1");
    await userEvent.keyboard(alt("ArrowRight"));
    await expect.poll(() => titles("In progress")).toEqual(["Card 1"]);
    expect(executed(shell)).toHaveLength(1);
  });
});

describe("a move the core refuses", () => {
  it("keeps the card in place and announces the core's message", async () => {
    const shell = seed();
    tasks(shell, TODO, ["1", "2"]);
    tasks(shell, DOING, ["3"]);
    await renderBoard();
    const message = `invalid: the workflow does not allow moving from ${TODO} to ${DOING}`;
    shell.state.failNext.set("core_execute:batch", refuse({ kind: "validation", message }));
    await focusCard("Card 1");
    await userEvent.keyboard(alt("ArrowRight"));
    await expect.poll(announced).toBe(`Card 1 was not moved. ${message}`);
    expect(titles("To do")).toEqual(["Card 1", "Card 2"]);
    expect(titles("In progress")).toEqual(["Card 3"]);
    expect(shell.state.items.find((item) => item.id === "1")?.status).toBe(TODO);
    await expect.poll(focused).toBe("Card 1");
  });

  it("does not say that a move failed when it cannot be told whether it was made", async () => {
    const shell = seed();
    tasks(shell, TODO, ["1", "2"]);
    await renderBoard();
    shell.state.writeFails.set("core_execute:batch", "unknown");
    await focusCard("Card 1");
    await userEvent.keyboard(alt("ArrowRight"));
    await expect.poll(announced).toContain("It is not known whether Card 1 was moved. storage: ");
    expect(page.getByText("The card could not be moved.", { exact: true }).elements()).toHaveLength(0);
  });

  it("keeps a card in its place after a refused reorder", async () => {
    const shell = seed();
    tasks(shell, TODO, ["1", "2", "3"]);
    await renderBoard();
    const message = "invalid: 3 is not another item of the same project";
    shell.state.failNext.set("core_execute:reorder_item", refuse({ kind: "validation", message }));
    await focusCard("Card 2");
    await userEvent.keyboard(alt("ArrowDown"));
    await expect.poll(announced).toBe(`Card 2 was not moved. ${message}`);
    expect(titles("To do")).toEqual(["Card 1", "Card 2", "Card 3"]);
    await expect.poll(focused).toBe("Card 2");
  });

  it("announces a lane that changed since it was loaded as a refusal, and sends nothing", async () => {
    const shell = seed();
    tasks(shell, TODO, ["1", "2", "3", "4"]);
    await renderBoard({ pageSize: 3 });
    await focusCard("Card 2");
    const asked = shell.callsOf("core_query:items").length;
    const release = gate(shell, "core_query:items");
    await userEvent.keyboard(alt("ArrowDown"));
    await expect.poll(() => shell.callsOf("core_query:items").length).toBeGreaterThan(asked);
    // The last loaded card has left the project, which the board has not heard of yet: the place
    // after three cards is no longer the place after Card 3.
    shell.state.items.splice(
      shell.state.items.findIndex((item) => item.id === "3"),
      1,
    );
    release();
    await expect
      .poll(announced)
      .toBe("Card 2 was not moved. The items have changed since they were loaded. Try again.");
    expect(executed(shell)).toEqual([]);
    expect(titles("To do")).toEqual(["Card 1", "Card 2", "Card 3"]);
    await expect.poll(focused).toBe("Card 2");
  });

  it("announces a read of the end of the lane that fails as a refusal, and sends nothing", async () => {
    const shell = seed();
    tasks(shell, TODO, ["1"]);
    tasks(shell, DOING, ["3"]);
    await renderBoard();
    await focusCard("Card 1");
    shell.state.failNext.set(
      "core_query:items",
      refuse({ kind: "storage", message: "the index could not be read" }),
    );
    await userEvent.keyboard(alt("ArrowRight"));
    await expect.poll(announced).toContain("Card 1 was not moved.");
    expect(executed(shell)).toEqual([]);
    expect(titles("To do")).toEqual(["Card 1"]);
  });
});

describe("a move whose workspace is switched while it is on its way", () => {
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

  const SWITCHED = "Card 2 was not moved. The workspace was switched before the move was sent.";

  // How the read of the card below ends in the workspace that is open after the switch.
  const reads: [string, (shell: Shell) => void][] = [
    ["is answered", () => {}],
    [
      "is refused",
      (shell) =>
        shell.state.failNext.set(
          "core_query:items",
          refuse({ kind: "storage", message: "the index could not be read" }),
        ),
    ],
    [
      "finds the lane changed",
      (shell) =>
        shell.state.items.splice(
          shell.state.items.findIndex((item) => item.id === "3"),
          1,
        ),
    ],
  ];

  it.each(reads)(
    "sends nothing, says so, and leaves the board free for the next move when the read %s",
    async (_name, ending) => {
      const shell = twoWorkspaces();
      tasks(shell, TODO, ["1", "2", "3", "4"]);
      await renderBoard({ pageSize: 3 });
      await focusCard("Card 2");
      const asked = shell.callsOf("core_query:items").length;
      const release = gate(shell, "core_query:items");
      await userEvent.keyboard(alt("ArrowDown"));
      await expect.poll(() => shell.callsOf("core_query:items").length).toBeGreaterThan(asked);
      await openWorkspace("w2");
      ending(shell);
      release();

      await expect.poll(announced).toBe(SWITCHED);
      expect(executed(shell)).toEqual([]);
      await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
      // The move is not left pending: the next one is taken.
      await focusCard("Card 2");
      await userEvent.keyboard(alt("ArrowUp"));
      await expect.poll(() => executed(shell)).toEqual([
        { type: "reorder_item", id: "2", between: [null, "1"] },
      ]);
    },
  );

  it("shows no error about the card when the command is refused as the old workspace's", async () => {
    const shell = twoWorkspaces();
    tasks(shell, TODO, ["1", "2", "3"]);
    await renderBoard();
    await focusCard("Card 2");
    const release = gate(shell, "core_execute:reorder_item");
    await userEvent.keyboard(alt("ArrowDown"));
    await expect.poll(() => shell.callsOf("core_execute")).toHaveLength(1);
    await openWorkspace("w2");
    shell.state.failNext.set(
      "core_execute:reorder_item",
      refuse({ kind: "workspace_changed", message: "the workspace w1 is no longer the open one" }),
    );
    release();

    await expect.poll(announced).toBe(SWITCHED);
    await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
    await focusCard("Card 2");
    await userEvent.keyboard(alt("ArrowUp"));
    await expect.poll(() => shell.callsOf("core_execute")).toHaveLength(2);
  });
});

describe("states in which the keys do nothing", () => {
  it("are without effect while the columns are loading", async () => {
    const shell = seed();
    tasks(shell, TODO, ["1", "2"]);
    let release: () => void = () => {};
    shell.state.gates.set(
      "core_query:items",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderWithCore(<Board onOpenItem={vi.fn()} projectId="p1" />);
    await expect.element(page.getByRole("region", { name: "To do" })).toBeInTheDocument();
    expect(document.querySelectorAll("[data-slot=board-card]")).toHaveLength(0);
    await userEvent.keyboard(`jklh{ArrowDown}${alt("ArrowRight")}${alt("ArrowUp")}`);
    await settle();
    expect(executed(shell)).toEqual([]);
    expect(announced()).toBe("");
    release();
    await expect.element(title("Card 1")).toBeInTheDocument();
    expect(announced()).toBe("");
  });

  it("leave the cards where they are in a read-only workspace, and say so", async () => {
    const shell = seed();
    tasks(shell, TODO, ["1", "2"]);
    await renderBoard({ readOnly: true });
    await focusCard("Card 1");
    await userEvent.keyboard(alt("ArrowDown"));
    await expect.poll(announced).toBe("Card 1 stays where it is: the workspace is read-only.");
    await userEvent.keyboard(alt("ArrowRight"));
    await settle();
    expect(shell.callsOf("core_execute")).toEqual([]);
    expect(titles("To do")).toEqual(["Card 1", "Card 2"]);
    // The focus still moves: it changes nothing.
    await userEvent.keyboard("j");
    await expect.poll(focused).toBe("Card 2");
  });

  it("are text in a field, which no key of the board touches", async () => {
    const shell = seed();
    tasks(shell, TODO, ["1", "2"]);
    await renderBoard();
    await page.getByRole("button", { name: "Add item to To do" }).click();
    const field = page.getByRole("textbox", { name: /New task title/ });
    await field.click();
    await userEvent.keyboard("jklh");
    await expect.element(field).toHaveValue("jklh");
    await settle();
    expect(document.activeElement).toBe(field.element());
    expect(executed(shell)).toEqual([]);
  });
});

describe("the keys on the board's route", () => {
  async function open() {
    const shell = seed();
    tasks(shell, TODO, ["1", "2"]);
    tasks(shell, DOING, ["3"]);
    const rendered = await renderApp("/projects/p1/board");
    await expect.element(title("Card 1")).toBeInTheDocument();
    return { shell, ...rendered };
  }

  it("move a card with the keys of the keymap, from the route", async () => {
    const { shell } = await open();
    await focusCard("Card 1");
    await userEvent.keyboard(`l${alt("ArrowDown")}`);
    await expect.poll(focused).toBe("Card 3");
    await userEvent.keyboard(alt("ArrowLeft"));
    await expect.poll(() => titles("To do")).toEqual(["Card 1", "Card 2", "Card 3"]);
    expect(executed(shell)).toEqual([
      {
        type: "batch",
        commands: [
          { type: "set_status", id: "3", status: TODO },
          { type: "reorder_item", id: "3", between: ["2", null] },
        ],
      },
    ]);
  });

  it("leave g then l to the shortcut layer, which goes to the list", async () => {
    const { router } = await open();
    await focusCard("Card 1");
    await userEvent.keyboard("gl");
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p1/list");
  });

  it("do not stop the shortcut layer's keys that follow a pause", async () => {
    const { router } = await open();
    await focusCard("Card 1");
    await userEvent.keyboard("g");
    await new Promise((resolve) => setTimeout(resolve, 1700));
    await userEvent.keyboard("l");
    await expect.poll(focused).toBe("Card 3");
    expect(router.state.location.pathname).toBe("/projects/p1/board");
  });

  it("are listed in the shortcuts dialog under Board", async () => {
    await open();
    await userEvent.keyboard("?");
    const dialog = page.getByRole("dialog", { name: "Keyboard shortcuts", exact: true });
    const section = dialog.getByRole("region", { name: "Board", exact: true });
    await expect.element(section).toBeInTheDocument();
    const rows = [...section.element().querySelectorAll("li")].map((row) => row.textContent);
    expect(rows).toEqual([
      "Next cardJor↓",
      "Previous cardKor↑",
      "Previous columnHor←",
      "Next columnLor→",
      "Open the itemEnter",
      "Move the card upAlt↑",
      "Move the card downAlt↓",
      "Move the card to the previous columnAlt←",
      "Move the card to the next columnAlt→",
    ]);
    expect(KEYMAP.filter((binding) => binding.scope === "board")).toHaveLength(rows.length);
  });
});
