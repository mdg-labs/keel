import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import type { FieldDef_Serialize } from "@/lib/bindings.gen";
import { WORKSPACE_INFO_KEY } from "@/lib/use-core";
import { installMatchMedia } from "@/test/match-media";
import {
  installMockCore,
  node,
  PERSON,
  person,
  refuse,
  workflow,
  workspaceInfo,
} from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
import { Board } from "./board";
import { PAGE_SIZE } from "./use-board-columns";

type Shell = ReturnType<typeof installMockCore>;

const TODO = "s-todo";
const DOING = "s-doing";
const DONE = "s-done";
const audit = { created_at: 0, created_by: PERSON, updated_at: 0, updated_by: PERSON };

const REQUIRED_FIELD: FieldDef_Serialize = {
  id: "f1",
  name: "Notes",
  field_type: "text",
  options: [],
  required: true,
  audit,
  tombstone: null,
};

/** A shell with the project `p1`, a workflow of three statuses and one person; `withWorkflow` off leaves the project without one. */
function seed(options: { withWorkflow?: boolean } = {}): Shell {
  const shell = installMockCore();
  const project = node("p1", "project", "KEEL", "Keel");
  if (options.withWorkflow !== false) project.workflow = "w1";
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

function task(shell: Shell, id: string, title: string, status: string | null) {
  const item = node(id, "task", `KEEL-${id}`, title);
  item.status = status;
  shell.state.items.push(item);
  return item;
}

function column(name: string) {
  return page.getByRole("region", { name, exact: true });
}

function created(shell: Shell): unknown[] {
  return shell
    .callsOf("core_execute:create_item")
    .map((call) => (call.payload as { command: unknown }).command);
}

async function renderBoard(options: { pageSize?: number; onOpenItem?: (id: string) => void } = {}) {
  return renderWithCore(
    <Board
      onOpenItem={options.onOpenItem ?? vi.fn()}
      pageSize={options.pageSize}
      projectId="p1"
    />,
  );
}

/** The computed colour a token resolves to, read off a probe so that colour spaces compare equal. */
function tokenColor(token: string): string {
  const probe = document.createElement("div");
  probe.style.backgroundColor = `var(--${token})`;
  document.body.append(probe);
  const color = getComputedStyle(probe).backgroundColor;
  probe.remove();
  return color;
}

/** The card of an item: the element the lane draws for it, the title button's ancestor. */
function cardOf(title: string): HTMLElement {
  const button = page.getByRole("button", { name: title, exact: true }).element();
  return button.closest("[data-slot=item-card]") as HTMLElement;
}

beforeEach(async () => {
  await page.viewport(1024, 768);
  installMatchMedia(false);
  window.localStorage.clear();
});

afterEach(async () => {
  await cleanup();
  clearMocks();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  window.localStorage.clear();
});

describe("the board", () => {
  it("draws a column per status in workflow order, with the count of each", async () => {
    const shell = seed();
    task(shell, "1", "First", TODO);
    task(shell, "2", "Second", TODO);
    task(shell, "3", "Third", DOING);
    await renderBoard();

    await expect.element(column("To do").getByText("2", { exact: true })).toBeInTheDocument();
    await expect.element(column("In progress").getByText("1", { exact: true })).toBeInTheDocument();
    await expect.element(column("Done").getByText("0", { exact: true })).toBeInTheDocument();
    const names = [...document.querySelectorAll("section[aria-label] h2")].map((heading) =>
      heading.textContent?.trim(),
    );
    expect(names).toEqual(["To do", "In progress", "Done"]);
  });

  it("asks each column for its status in rank order, a page at a time", async () => {
    const shell = seed();
    task(shell, "1", "First", TODO);
    await renderBoard();
    await expect.element(page.getByRole("button", { name: "First", exact: true })).toBeInTheDocument();

    const queries = shell
      .callsOf("core_query:items")
      .map((call) => (call.payload as { query: Record<string, unknown> }).query);
    expect(queries).toHaveLength(3);
    for (const [index, status] of [TODO, DOING, DONE].entries()) {
      expect(queries[index]).toEqual({
        type: "items",
        filter: {
          type: "and",
          value: [
            { type: "predicate", value: { type: "project", projects: ["p1"] } },
            { type: "predicate", value: { type: "kind", kinds: ["epic", "task", "subtask"] } },
            { type: "predicate", value: { type: "status", statuses: [status] } },
          ],
        },
        sort: [{ key: { type: "rank" }, direction: "ascending" }],
        page: { limit: PAGE_SIZE, offset: 0 },
      });
    }
  });

  it("lists the cards of a column in the order the core answers, which is rank order", async () => {
    const shell = seed();
    task(shell, "1", "Alpha", TODO);
    task(shell, "2", "Bravo", TODO);
    task(shell, "3", "Charlie", TODO);
    await renderBoard();
    await expect.element(page.getByRole("button", { name: "Charlie", exact: true })).toBeInTheDocument();
    const titles = [
      ...(document.querySelector("[data-testid=column-cards]")?.querySelectorAll("button") ?? []),
    ].map((button) => button.textContent);
    expect(titles).toEqual(["Alpha", "Bravo", "Charlie"]);
  });

  it("shows key, title, priority mark, assignees and due date on a card", async () => {
    const shell = seed();
    const item = task(shell, "7", "Ship the board", DOING);
    item.priority = "urgent";
    item.assignees = ["u1"];
    item.due_date = "2026-04-30";
    await renderBoard();

    const card = column("In progress");
    await expect.element(card.getByText("KEEL-7", { exact: true })).toBeInTheDocument();
    await expect.element(card.getByRole("button", { name: "Ship the board" })).toBeInTheDocument();
    await expect.element(card.getByRole("img", { name: "Urgent priority" })).toBeInTheDocument();
    await expect.element(card.getByRole("img", { name: "Ada Lovelace" })).toBeInTheDocument();
    await expect.element(card.getByText("Apr 30, 2026", { exact: true })).toBeInTheDocument();
  });

  it("draws a card with its hairline, its radius and padding, and the key and the avatars on the first line", async () => {
    const shell = seed();
    const item = task(shell, "7", "Ship the board", DOING);
    item.assignees = ["u1"];
    await renderBoard();
    await expect.element(page.getByRole("button", { name: "Ship the board" })).toBeInTheDocument();

    const card = cardOf("Ship the board");
    const style = getComputedStyle(card);
    expect(style.backgroundColor).toBe(tokenColor("card"));
    expect(style.borderTopWidth).toBe("1px");
    expect(style.borderTopColor).toBe(tokenColor("card-border"));
    expect(style.borderTopLeftRadius).toBe("8px");
    expect(style.paddingTop).toBe("12px");
    expect(style.rowGap).toBe("6px");
    const key = card.querySelector("[data-slot=item-key]") as HTMLElement;
    const avatars = card.querySelector("[data-slot=avatar-stack]") as HTMLElement;
    expect(key.getBoundingClientRect().top).toBeLessThan(
      (card.querySelector("button") as HTMLElement).getBoundingClientRect().top,
    );
    expect(avatars.getBoundingClientRect().left).toBeGreaterThan(key.getBoundingClientRect().right);
    expect(avatars.getBoundingClientRect().height).toBe(20);
    // Without a priority and a due date there is no line of marks.
    expect(card.querySelectorAll("[data-slot=priority-mark], [data-slot=chip]")).toHaveLength(0);
  });

  it("shows the hover border of a card, and the brand ring when the keyboard focuses it", async () => {
    const shell = seed();
    task(shell, "1", "Focus me", TODO);
    await renderBoard();
    await expect.element(page.getByRole("button", { name: "Focus me" })).toBeInTheDocument();
    const card = cardOf("Focus me");
    // The pointer stays where an earlier test left it, and a card that is drawn under it takes the
    // hover border a moment later. The lane of another status takes the pointer off the card, and
    // the border settles on its resting colour.
    await column("Done").hover();
    await expect.poll(() => getComputedStyle(card).borderTopColor).toBe(tokenColor("card-border"));
    const resting = getComputedStyle(card).boxShadow;
    expect(resting).not.toContain("0px 0px 0px 2px");

    await page.getByRole("button", { name: "Focus me" }).hover();
    await expect
      .poll(() => getComputedStyle(card).borderTopColor)
      .toBe(tokenColor("card-border-hover"));

    // The lane's add button comes first, then the card.
    await userEvent.keyboard("{Tab}");
    await userEvent.keyboard("{Tab}");
    await expect.element(page.getByRole("button", { name: "Focus me" })).toHaveFocus();
    const ring = getComputedStyle(card).boxShadow;
    expect(ring).not.toBe(resting);
    expect(ring).toContain("0px 0px 0px 2px");
  });

  it("limits a title to three lines", async () => {
    const shell = seed();
    task(shell, "1", Array.from({ length: 60 }, () => "word").join(" "), TODO);
    await renderBoard();
    await expect.element(page.getByRole("button", { name: /^word/ })).toBeInTheDocument();
    const title = document.querySelector("[data-slot=item-card] button span") as HTMLElement;
    const lines = title.getBoundingClientRect().height / 20;
    expect(lines).toBe(3);
  });

  it("shows a due date before today in the overdue colour, unless the item is done", async () => {
    const shell = seed();
    task(shell, "1", "Late", TODO).due_date = "2020-01-02";
    task(shell, "2", "Later", TODO).due_date = `${new Date().getFullYear() + 1}-06-01`;
    task(shell, "3", "Finished", DONE).due_date = "2020-01-02";
    await renderBoard();
    await expect.element(page.getByRole("button", { name: "Finished" })).toBeInTheDocument();
    const chip = (title: string) =>
      cardOf(title).querySelector("[data-slot=chip]") as HTMLElement;
    expect(getComputedStyle(chip("Late")).color).toBe(tokenColor("overdue"));
    expect(getComputedStyle(chip("Later")).color).not.toBe(tokenColor("overdue"));
    expect(getComputedStyle(chip("Finished")).color).not.toBe(tokenColor("overdue"));
  });

  it("shows a due date relative to today within a week, with the exact date on hover", async () => {
    vi.useFakeTimers({ now: new Date(2026, 3, 5, 12, 0, 0), toFake: ["Date"] });
    const shell = seed();
    task(shell, "1", "Soon", TODO).due_date = "2026-04-06";
    task(shell, "2", "Far", TODO).due_date = "2026-05-20";
    await renderBoard();
    await expect.element(page.getByRole("button", { name: "Far" })).toBeInTheDocument();
    const time = (title: string) => cardOf(title).querySelector("time") as HTMLElement;
    expect(time("Soon").textContent).toBe("Tomorrow");
    expect(time("Soon").getAttribute("datetime")).toBe("2026-04-06");
    expect(time("Soon").getAttribute("title")).toBe("Apr 6, 2026");
    expect(time("Far").textContent).toBe("May 20, 2026");
  });

  it("dims a card of a done status and keeps its title in the muted colour", async () => {
    const shell = seed();
    task(shell, "1", "Open work", DOING);
    task(shell, "2", "Closed work", DONE);
    await renderBoard();
    await expect.element(page.getByRole("button", { name: "Closed work" })).toBeInTheDocument();

    const title = (name: string) => page.getByRole("button", { name }).element() as HTMLElement;
    // The muted colour is checked for 4.5:1 on the card in styles/tokens.test.tsx; the title is
    // that colour at full opacity, so the dimming does not cost it contrast.
    expect(getComputedStyle(title("Closed work")).color).toBe(tokenColor("muted-foreground"));
    expect(getComputedStyle(title("Open work")).color).not.toBe(tokenColor("muted-foreground"));
    expect(getComputedStyle(cardOf("Closed work")).opacity).toBe("1");
  });

  it("appends the next page with Load more, and the count stays the total", async () => {
    const shell = seed();
    for (let index = 1; index <= 5; index += 1) task(shell, String(index), `Task ${index}`, TODO);
    await renderBoard({ pageSize: 2 });

    await expect.element(column("To do").getByText("5", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Task 2", exact: true })).toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Task 3", exact: true })).not.toBeInTheDocument();

    await column("To do").getByRole("button", { name: "Load more" }).click();
    await expect.element(page.getByRole("button", { name: "Task 4", exact: true })).toBeInTheDocument();
    await column("To do").getByRole("button", { name: "Load more" }).click();
    await expect.element(page.getByRole("button", { name: "Task 5", exact: true })).toBeInTheDocument();
    await expect
      .element(column("To do").getByRole("button", { name: "Load more" }))
      .not.toBeInTheDocument();
    const offsets = shell
      .callsOf("core_query:items")
      .map((call) => (call.payload as { query: { page: { offset: number } } }).query.page)
      .map((paged) => paged.offset)
      .filter((offset) => offset > 0);
    expect(offsets).toEqual([2, 4]);
  });

  it("does not add a next page to the pages from before a change while the column refreshes", async () => {
    const shell = seed();
    for (let index = 1; index <= 5; index += 1) task(shell, String(index), `Task ${index}`, TODO);
    await renderBoard({ pageSize: 2 });
    await expect.element(page.getByRole("button", { name: "Task 2", exact: true })).toBeInTheDocument();
    const loadMore = column("To do").getByRole("button", { name: "Load more" });
    await expect.element(loadMore).toBeEnabled();

    // The refresh that follows the change is held open.
    let release: () => void = () => {};
    shell.state.gates.set(
      "core_query:items",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    const before = shell.callsOf("core_query:items").length;
    const moved = shell.state.items.find((item) => item.id === "1");
    if (moved) moved.status = DOING;
    await shell.emitChange([{ type: "item", id: "1" }]);
    await expect.poll(() => shell.callsOf("core_query:items").length).toBeGreaterThan(before);
    await expect.element(loadMore).toBeDisabled();

    release();
    await expect
      .element(column("In progress").getByRole("button", { name: "Task 1", exact: true }))
      .toBeInTheDocument();
    await expect.element(loadMore).toBeEnabled();
    await loadMore.click();
    await expect.element(page.getByRole("button", { name: "Task 4", exact: true })).toBeInTheDocument();
    expect(
      [...document.querySelectorAll("[data-testid=column-cards] button")].filter(
        (button) => button.textContent === "Task 1",
      ),
    ).toHaveLength(1);
    await expect
      .element(column("To do").getByRole("button", { name: "Task 1", exact: true }))
      .not.toBeInTheDocument();
  });

  it("does not cancel a refresh that starts before the retry of a failed next page is pressed", async () => {
    const shell = seed();
    for (let index = 1; index <= 5; index += 1) task(shell, String(index), `Task ${index}`, TODO);
    const { client } = await renderBoard({ pageSize: 2 });
    await expect.element(page.getByRole("button", { name: "Task 2", exact: true })).toBeInTheDocument();
    shell.state.failNext.set(
      "core_query:items",
      refuse({ kind: "storage", message: "the disk is gone" }),
    );
    await column("To do").getByRole("button", { name: "Load more" }).click();
    await expect
      .element(column("To do").getByText("The next items could not be loaded", { exact: true }))
      .toBeInTheDocument();
    const retry = column("To do").getByRole("button", { name: "Try again" }).element() as HTMLElement;

    // A refresh starts and is held open; the retry is pressed before the lane draws that.
    let release: () => void = () => {};
    shell.state.gates.set(
      "core_query:items",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    const moved = shell.state.items.find((item) => item.id === "1");
    if (moved) moved.status = DOING;
    void client.invalidateQueries();
    retry.click();
    release();

    await expect
      .element(column("In progress").getByRole("button", { name: "Task 1", exact: true }))
      .toBeInTheDocument();
    await expect
      .element(column("To do").getByRole("button", { name: "Task 1", exact: true }))
      .not.toBeInTheDocument();
    await expect.element(column("To do").getByText("4", { exact: true })).toBeInTheDocument();
    await column("To do").getByRole("button", { name: "Load more" }).click();
    await expect.element(page.getByRole("button", { name: "Task 4", exact: true })).toBeInTheDocument();
    await expect
      .element(column("To do").getByRole("button", { name: "Task 1", exact: true }))
      .not.toBeInTheDocument();
  });

  it("shows an item whose stored status was deleted in the column of the status the core gives it", async () => {
    const shell = seed();
    task(shell, "1", "Orphan", "deleted-status");
    shell.state.shownStatus.set("1", DOING);
    await renderBoard();
    await expect
      .element(column("In progress").getByRole("button", { name: "Orphan", exact: true }))
      .toBeInTheDocument();
    await expect
      .element(column("To do").getByRole("button", { name: "Orphan", exact: true }))
      .not.toBeInTheDocument();
  });

  it("opens the item of a clicked card", async () => {
    const shell = seed();
    task(shell, "1", "Open me", TODO);
    const onOpenItem = vi.fn();
    await renderBoard({ onOpenItem });
    await page.getByRole("button", { name: "Open me", exact: true }).click();
    expect(onOpenItem).toHaveBeenCalledWith("1");
  });
});

describe("the states of the board", () => {
  it("shows skeleton cards in a column until its items arrive", async () => {
    const shell = seed();
    task(shell, "1", "Late", TODO);
    let release = () => {};
    shell.state.gates.set(
      "core_query:items",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderBoard();
    await expect.element(column("To do")).toBeInTheDocument();
    await expect
      .element(page.getByRole("status", { name: "Loading items in To do" }))
      .toBeInTheDocument();
    expect(document.querySelectorAll("[data-slot=skeleton]").length).toBeGreaterThan(0);

    release();
    await expect.element(page.getByRole("button", { name: "Late", exact: true })).toBeInTheDocument();
    await expect
      .element(page.getByRole("status", { name: "Loading items in To do" }))
      .not.toBeInTheDocument();
  });

  it("shows lanes of skeleton cards, and no spinner, only after 200 ms while the board loads", async () => {
    const shell = seed();
    let release = () => {};
    shell.state.gates.set(
      "core_query:list_workflows",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderBoard();
    expect(document.querySelectorAll("[role=status]")).toHaveLength(0);
    expect(document.querySelectorAll("[data-slot=skeleton]")).toHaveLength(0);
    await expect.element(page.getByRole("status", { name: "Loading board" })).toBeInTheDocument();
    const loading = page.getByRole("status", { name: "Loading board" }).element();
    expect(loading.querySelectorAll("[data-slot=skeleton]").length).toBeGreaterThan(0);
    expect(loading.querySelectorAll(".animate-spin")).toHaveLength(0);
    const lanes = [...loading.querySelectorAll("[data-testid=board-skeleton] > div")];
    expect(lanes).toHaveLength(3);
    expect(getComputedStyle(lanes[0] as Element).width).toBe("288px");
    expect(document.querySelectorAll("[role=status] [role=status]")).toHaveLength(0);

    release();
    await expect.element(column("To do")).toBeInTheDocument();
    await expect
      .element(page.getByRole("status", { name: "Loading board" }))
      .not.toBeInTheDocument();
  });

  it("shows an empty lane without any text of its own, as a named lane with a count of 0", async () => {
    seed();
    await renderBoard();
    await expect.element(column("Done").getByText("0", { exact: true })).toBeInTheDocument();
    expect(column("Done").element().querySelector("[data-slot=count]")?.getAttribute("aria-label")).toBe(
      "0 items",
    );
    expect(page.getByText("No items", { exact: true }).elements()).toHaveLength(0);
    // Besides its header (name, count, add button) and the quick add, the lane says nothing.
    const body = column("Done").element().querySelector("[data-testid=column-cards]") as HTMLElement;
    expect(body.textContent).toBe("");
    await expect
      .element(column("Done").getByRole("button", { name: "Add task to Done" }))
      .toBeInTheDocument();
  });

  it("shows why the board could not be loaded and loads it on a retry", async () => {
    const shell = seed();
    task(shell, "1", "Back again", TODO);
    shell.state.failNext.set(
      "core_query:list_workflows",
      refuse({ kind: "storage", message: "the disk is gone" }),
    );
    await renderBoard();
    await expect.element(page.getByText("The board could not be loaded", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText("the disk is gone", { exact: true })).toBeInTheDocument();

    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(page.getByRole("button", { name: "Back again", exact: true })).toBeInTheDocument();
    await expect
      .element(page.getByText("The board could not be loaded", { exact: true }))
      .not.toBeInTheDocument();
  });

  it("shows the error of one column in that column, with a retry", async () => {
    const shell = seed();
    task(shell, "1", "Fine", TODO);
    task(shell, "2", "Broken", DOING);
    shell.state.failNext.set(
      "core_query:items",
      refuse({ kind: "storage", message: "the disk is gone" }),
    );
    await renderBoard();
    // Failed queries are retried once by the client before they show; the first column asked fails.
    await expect
      .element(page.getByText("The items in To do could not be loaded", { exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Broken", exact: true })).toBeInTheDocument();

    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(page.getByRole("button", { name: "Fine", exact: true })).toBeInTheDocument();
  });

  it("explains a project without a workflow instead of drawing columns", async () => {
    const shell = seed({ withWorkflow: false });
    await renderBoard();
    await expect.element(page.getByText("No workflow", { exact: true })).toBeInTheDocument();
    await expect
      .element(page.getByText("This project has no workflow, so there are no columns to show."))
      .toBeInTheDocument();
    expect(document.querySelector("[data-testid=board]")).toBeNull();
    expect(shell.callsOf("core_query:items")).toEqual([]);
  });
});

describe("a lane", () => {
  it("is a lane surface with a 12 px radius, 12 px from the next, and a header of 32 px", async () => {
    seed();
    await renderBoard();
    await expect.element(column("Done")).toBeInTheDocument();
    const lanes = [...document.querySelectorAll<HTMLElement>("section[aria-label]")];
    expect(lanes).toHaveLength(3);
    const style = getComputedStyle(lanes[0] as HTMLElement);
    expect(style.backgroundColor).toBe(tokenColor("lane"));
    expect(style.borderTopLeftRadius).toBe("12px");
    expect((lanes[0] as HTMLElement).getBoundingClientRect().width).toBe(288);
    expect(
      (lanes[1] as HTMLElement).getBoundingClientRect().left -
        (lanes[0] as HTMLElement).getBoundingClientRect().right,
    ).toBe(12);
    const header = (lanes[0] as HTMLElement).querySelector("header") as HTMLElement;
    expect(header.getBoundingClientRect().height).toBe(32);
  });

  it("has the status mark of its category, its name in weight 500 and a tooltip on its add button", async () => {
    seed();
    await renderBoard();
    await expect.element(column("Done")).toBeInTheDocument();
    const marks = [...document.querySelectorAll("header [data-slot=status-mark]")].map((mark) =>
      mark.getAttribute("data-category"),
    );
    expect(marks).toEqual(["todo", "in_progress", "done"]);
    const name = column("To do").element().querySelector("h2") as HTMLElement;
    expect(getComputedStyle(name).fontWeight).toBe("500");

    const add = column("To do").getByRole("button", { name: "Add item to To do" });
    await add.hover();
    await expect.element(page.getByText("Add item to To do", { exact: true })).toBeInTheDocument();
  });

  it("opens and focuses its quick add from the add button of its header", async () => {
    seed();
    await renderBoard();
    await column("In progress").getByRole("button", { name: "Add item to In progress" }).click();
    const input = page.getByRole("textbox", { name: "New task title in In progress" });
    await expect.element(input).toHaveFocus();

    (page.getByRole("button", { name: "Add item to In progress" }).element() as HTMLElement).focus();
    await userEvent.keyboard("{Enter}");
    await expect.element(input).toHaveFocus();
  });

  it("shows skeleton cards of the card's shape only after 200 ms", async () => {
    const shell = seed();
    task(shell, "1", "Late", TODO);
    shell.state.gates.set("core_query:items", new Promise<void>(() => {}));
    await renderBoard();
    await expect.element(column("To do")).toBeInTheDocument();
    expect(document.querySelectorAll("[data-slot=skeleton]")).toHaveLength(0);
    await expect
      .element(page.getByRole("status", { name: "Loading items in To do" }))
      .toBeInTheDocument();
    const skeleton = document.querySelector("[aria-label='Loading items in To do'] > div") as HTMLElement;
    const style = getComputedStyle(skeleton);
    expect(style.borderTopLeftRadius).toBe("8px");
    expect(style.paddingTop).toBe("12px");
    expect(style.rowGap).toBe("6px");
  });
});

describe("the quick add of a column", () => {
  it("creates a task in the status of the column and shows it there", async () => {
    const shell = seed();
    task(shell, "1", "Existing", DOING);
    await renderBoard();
    await column("In progress").getByRole("button", { name: "Add task to In progress" }).click();
    const input = page.getByRole("textbox", { name: "New task title in In progress" });
    await input.fill("Fresh task");
    await userEvent.keyboard("{Enter}");

    await expect.poll(() => created(shell)).toEqual([
      { type: "create_item", kind: "task", parent: "p1", title: "Fresh task", status: DOING },
    ]);
    await expect
      .element(column("In progress").getByRole("button", { name: "Fresh task", exact: true }))
      .toBeInTheDocument();
    await expect.element(input).toHaveValue("");
    await expect.element(input).toHaveFocus();
  });

  it("keeps a title typed while the create is under way, and clears the one that was sent", async () => {
    const shell = seed();
    let release = () => {};
    shell.state.gates.set(
      "core_execute:create_item",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderBoard();
    await column("To do").getByRole("button", { name: "Add task to To do" }).click();
    const input = page.getByRole("textbox", { name: "New task title in To do" });
    await input.fill("First");
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => created(shell)).toHaveLength(1);
    await input.fill("Second");
    release();

    await expect
      .element(column("To do").getByRole("button", { name: "First", exact: true }))
      .toBeInTheDocument();
    await expect.element(input).toHaveValue("Second");
    expect(created(shell)).toEqual([
      { type: "create_item", kind: "task", parent: "p1", title: "First", status: TODO },
    ]);
  });

  it("keeps a title typed while the required fields are read, and hands the one that was sent to the dialog", async () => {
    const shell = seed();
    shell.state.fields.push(REQUIRED_FIELD);
    await renderBoard();
    await column("To do").getByRole("button", { name: "Add task to To do" }).click();
    let release = () => {};
    shell.state.gates.set(
      "core_query:list_fields",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    const input = page.getByRole("textbox", { name: "New task title in To do" });
    await input.fill("First");
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => shell.callsOf("core_query:list_fields").length).toBeGreaterThan(0);
    await input.fill("Second");
    release();

    await expect.element(page.getByRole("textbox", { name: "Title", exact: true })).toHaveValue("First");
    await userEvent.keyboard("{Escape}");
    await expect.element(page.getByRole("textbox", { name: "Title", exact: true })).not.toBeInTheDocument();
    await column("To do").getByRole("button", { name: "Add task to To do" }).click();
    await expect
      .element(page.getByRole("textbox", { name: "New task title in To do" }))
      .toHaveValue("Second");
    expect(created(shell)).toEqual([]);
  });

  it("sends nothing for a blank title, and Escape closes the input", async () => {
    const shell = seed();
    await renderBoard();
    await column("To do").getByRole("button", { name: "Add task to To do" }).click();
    const input = page.getByRole("textbox", { name: "New task title in To do" });
    await input.fill("   ");
    await userEvent.keyboard("{Enter}");
    expect(shell.callsOf("core_execute")).toEqual([]);

    await userEvent.keyboard("{Escape}");
    await expect.element(input).not.toBeInTheDocument();
    await expect
      .element(column("To do").getByRole("button", { name: "Add task to To do" }))
      .toBeInTheDocument();
  });

  it("keeps the title and shows the message when the create failed", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:create_item",
      refuse({ kind: "storage", message: "The workspace could not be written." }),
    );
    await renderBoard();
    await column("To do").getByRole("button", { name: "Add task to To do" }).click();
    const input = page.getByRole("textbox", { name: "New task title in To do" });
    await input.fill("Keep this");
    await userEvent.keyboard("{Enter}");
    await expect.element(page.getByRole("alert")).toHaveTextContent("The workspace could not be written.");
    await expect.element(input).toHaveValue("Keep this");
    expect(shell.state.items).toHaveLength(0);
  });

  it("opens the New item dialog in the status of the column for a project with required fields", async () => {
    const shell = seed();
    shell.state.fields.push(REQUIRED_FIELD);
    await renderBoard();
    await column("In progress").getByRole("button", { name: "Add task to In progress" }).click();
    await page.getByRole("textbox", { name: "New task title in In progress" }).fill("Needs notes");
    await userEvent.keyboard("{Enter}");

    await expect
      .element(page.getByRole("textbox", { name: "Title", exact: true }))
      .toHaveValue("Needs notes");
    expect(created(shell)).toEqual([]);
    await page.getByRole("textbox", { name: "Notes", exact: true }).fill("Because");
    await page.getByRole("button", { name: "Create item" }).click();
    await expect.poll(() => created(shell)).toEqual([
      {
        type: "create_item",
        kind: "task",
        parent: "p1",
        title: "Needs notes",
        status: DOING,
        fields: { f1: "Because" },
      },
    ]);
  });
});

describe("the board route", () => {
  it("fills the height of the pane below the toolbar, and scrolls inside the lane", async () => {
    const shell = seed();
    for (let index = 1; index <= 40; index += 1) task(shell, String(index), `Task ${index}`, TODO);
    await page.viewport(1024, 600);
    await renderApp("/projects/p1/board");
    await expect.element(page.getByRole("button", { name: "Task 1", exact: true })).toBeInTheDocument();

    const toolbar = document.querySelector("[data-slot=toolbar]") as HTMLElement;
    const board = document.querySelector("[data-testid=board]") as HTMLElement;
    const lane = column("To do").element() as HTMLElement;
    const empty = column("Done").element() as HTMLElement;
    expect(lane.getBoundingClientRect().top).toBeGreaterThanOrEqual(toolbar.getBoundingClientRect().bottom);
    expect(lane.getBoundingClientRect().bottom).toBeLessThanOrEqual(window.innerHeight);
    expect(empty.getBoundingClientRect().height).toBe(lane.getBoundingClientRect().height);
    expect(board.getBoundingClientRect().bottom).toBeLessThanOrEqual(window.innerHeight);
    const cards = lane.querySelector("[data-testid=column-cards]") as HTMLElement;
    expect(cards.scrollHeight).toBeGreaterThan(cards.clientHeight);
    expect(document.documentElement.scrollHeight).toBeLessThanOrEqual(window.innerHeight);
  });

  it("scrolls sideways when the lanes do not fit the window", async () => {
    const shell = seed();
    shell.state.workflows[0] = workflow(
      "w1",
      Array.from({ length: 6 }, (_, index) => ({
        id: `s${index}`,
        name: `Status ${index}`,
        category: "todo" as const,
        color: "#6b7280",
      })),
    );
    await renderApp("/projects/p1/board");
    await expect.element(page.getByRole("region", { name: "Status 5" })).toBeInTheDocument();
    const board = document.querySelector("[data-testid=board]") as HTMLElement;
    expect(board.scrollWidth).toBeGreaterThan(board.clientWidth);
    expect(document.documentElement.scrollWidth).toBeLessThanOrEqual(window.innerWidth);
    expect(column("Status 0").element().getBoundingClientRect().width).toBe(288);
  });

  it("is reached from the project's Board link, and the List link goes back", async () => {
    const shell = seed();
    task(shell, "1", "On the board", TODO);
    const { router } = await renderApp("/projects/p1/list");
    await expect
      .element(page.getByRole("link", { name: "List", exact: true }))
      .toHaveAttribute("aria-current", "page");

    await page.getByRole("link", { name: "Board", exact: true }).click();
    await expect.element(column("To do")).toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/projects/p1/board");
    await expect
      .element(page.getByRole("link", { name: "Board", exact: true }))
      .toHaveAttribute("aria-current", "page");

    await page.getByRole("link", { name: "List", exact: true }).click();
    await expect.element(page.getByRole("table")).toBeInTheDocument();
    expect(router.state.location.pathname).toBe("/projects/p1/list");
    expect(shell.callsOf("core_query:items").length).toBeGreaterThan(0);
  });

  it("puts the item of a clicked card in the URL, which opens the detail panel", async () => {
    const shell = seed();
    task(shell, "1", "Open me", TODO);
    const { router } = await renderApp("/projects/p1/board");
    await page.getByRole("button", { name: "Open me", exact: true }).click();
    expect(router.state.location.search).toMatchObject({ item: "1" });
    expect(router.state.location.pathname).toBe("/projects/p1/board");
  });
});

describe("the hidden-item notice", () => {
  it("spans the pane from edge to edge, with no padding around it", async () => {
    const shell = seed();
    task(shell, "1", "Existing", TODO);
    await renderWithCore(
      <div className="flex h-svh flex-col" data-testid="pane">
        <Board
          conditions={[{ field: "status", is: [TODO] }]}
          onOpenItem={vi.fn()}
          projectId="p1"
        />
      </div>,
    );
    await column("In progress").getByRole("button", { name: "Add task to In progress" }).click();
    await page.getByRole("textbox", { name: "New task title in In progress" }).fill("Elsewhere");
    await userEvent.keyboard("{Enter}");
    const notice = page.getByRole("alert");
    await expect.element(notice).toBeInTheDocument();
    await expect
      .element(page.getByText("The item you added does not match the active filters, so it is not shown."))
      .toBeInTheDocument();
    await expect.element(notice.getByRole("button", { name: "Clear filters" })).toBeInTheDocument();

    const pane = page.getByTestId("pane").element().getBoundingClientRect();
    const strip = notice.element().getBoundingClientRect();
    expect(strip.left).toBe(pane.left);
    expect(strip.right).toBe(pane.right);
  });
});

describe("the quick add of a column in a read-only workspace", () => {
  it("disables the header's add button and the Add task button of every column, and sends nothing", async () => {
    const shell = seed();
    task(shell, "1", "Existing", TODO);
    const { client } = await renderBoard();
    await expect.element(column("To do").getByRole("button", { name: "Existing", exact: true })).toBeInTheDocument();
    await expect.element(column("To do").getByRole("button", { name: "Add task to To do" })).toBeEnabled();
    await expect.element(column("To do").getByRole("button", { name: "Add item to To do" })).toBeEnabled();
    client.setQueryData(WORKSPACE_INFO_KEY, workspaceInfo(true));
    for (const name of ["To do", "In progress", "Done"]) {
      await expect.element(column(name).getByRole("button", { name: `Add task to ${name}` })).toBeDisabled();
      await expect.element(column(name).getByRole("button", { name: `Add item to ${name}` })).toBeDisabled();
    }
    await expect.element(column("To do").getByRole("button", { name: "Existing", exact: true })).toBeVisible();
    expect(shell.callsOf("core_execute")).toEqual([]);
  });

  it("disables the input of a quick add that was open when the workspace became read-only", async () => {
    const shell = seed();
    const { client } = await renderBoard();
    await column("To do").getByRole("button", { name: "Add task to To do" }).click();
    const input = page.getByRole("textbox", { name: "New task title in To do" });
    await input.fill("Typed before");
    client.setQueryData(WORKSPACE_INFO_KEY, workspaceInfo(true));
    await expect.element(input).toBeDisabled();
    expect(shell.callsOf("core_execute")).toEqual([]);
  });
});
