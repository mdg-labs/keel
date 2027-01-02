// The list fills its pane by the stylesheet's flex layout, and the rows are dropped on the targets it lays out.
import { clearMocks } from "@tauri-apps/api/mocks";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import type { Condition } from "@/features/filters/ast";
import type { GroupBy } from "@/features/filters/url";
import type { ItemRow_Serialize } from "@/lib/bindings.gen";
import { openWorkspace } from "@/lib/core";
import { WORKSPACE_INFO_KEY } from "@/lib/use-core";
import { installMatchMedia } from "@/test/match-media";
import {
  installMockCore,
  node,
  person,
  refuse,
  workflow,
  workspaceInfo,
} from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
import { setViewport } from "@/test/viewport";
import { DEFAULT_SORT, isManualOrder, type ListSort } from "../list-search";
import { ListView } from "../list-view";
import { applyReorder } from "./use-reorder";

type Shell = ReturnType<typeof installMockCore>;

const TODO = "s-todo";
const DOING = "s-doing";
const HINT = /only in manual order/;

/** A shell with the project `p1`, a workflow of two statuses and the tasks `ids`, ranked in that order, in To do. */
function seed(ids: string[], status: (id: string) => string = () => TODO): Shell {
  const shell = installMockCore();
  shell.state.projects.push(node("p1", "project", "KEEL", "Keel"));
  shell.state.workflows.push(
    workflow("w1", [
      { id: TODO, name: "To do", category: "todo", color: "#6b7280" },
      { id: DOING, name: "In progress", category: "in_progress", color: "#3b82f6" },
    ]),
  );
  shell.state.people.push(person("u1", "Ada Lovelace"));
  for (const [index, id] of ids.entries()) {
    const item = node(id, "task", `KEEL-${id}`, `Task ${id}`);
    item.status = status(id);
    item.rank = String(index + 1);
    shell.state.items.push(item);
  }
  return shell;
}

/** The pane a list that is rendered on its own fills: a window-high flex column, as the app's frame is. */
function Pane({ children }: { children: ReactNode }) {
  return <div className="flex h-svh flex-col">{children}</div>;
}

async function renderList(
  options: {
    sorts?: ListSort[];
    group?: GroupBy;
    conditions?: Condition[];
    pageSize?: number;
    readOnly?: boolean;
    onOpenItem?: (id: string) => void;
  } = {},
) {
  const { client } = await renderWithCore(
    <Pane>
      <ListView
        conditions={options.conditions}
        group={options.group}
        onOpenItem={options.onOpenItem ?? (() => {})}
        onSortsChange={() => {}}
        pageSize={options.pageSize}
        projectId="p1"
        sorts={options.sorts ?? [DEFAULT_SORT]}
      />
    </Pane>,
  );
  if (options.readOnly) client.setQueryData(WORKSPACE_INFO_KEY, workspaceInfo(true));
  return client;
}

/** The titles of the rows, top to bottom. */
function titles(): string[] {
  return [...document.querySelectorAll("[data-testid=list-scroller] [role=row] button[data-row-focus]")].map(
    (button) => button.textContent ?? "",
  );
}

function handles(): HTMLButtonElement[] {
  return [...document.querySelectorAll<HTMLButtonElement>("[data-slot=sortable-row] button[aria-label^='Drag to reorder']")];
}

function handle(id: string) {
  return page.getByRole("button", { name: `Drag to reorder KEEL-${id}` });
}

function rowOf(id: string): HTMLElement {
  const title = page.getByRole("button", { name: `Task ${id}`, exact: true }).element();
  return title.closest("[data-slot=sortable-row]") as HTMLElement;
}

/** How far the library has moved a row to make room for the one that is carried, in px. */
function shiftOf(id: string): number {
  return Number(/translate3d\(0px, (-?[\d.]+)px/.exec(rowOf(id).style.transform)?.[1] ?? 0);
}

type Point = { x: number; y: number };

function centre(element: Element): Point {
  const rect = element.getBoundingClientRect();
  return { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 };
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

/** Picks the row `id` up by its handle and carries it to the height of the middle of the row `over`. */
async function dragTo(id: string, over: string, release = true) {
  const grip = handle(id).element() as HTMLButtonElement;
  const start = centre(grip);
  fire(grip, "pointerdown", start);
  // Past the distance that tells a drag from a click.
  fire(document, "pointermove", { x: start.x + 8, y: start.y });
  await settle();
  const end = { x: start.x, y: centre(rowOf(over)).y };
  fire(document, "pointermove", end);
  // A drop goes where the last render put the row, not where the pointer is: the row it is over
  // makes room once that render has happened. A handle that is disabled starts no drag.
  if (grip.disabled || over === id) await settle();
  else await expect.poll(() => shiftOf(over)).not.toBe(0);
  if (release) {
    fire(document, "pointerup", end);
    await settle();
  }
}

function executed(shell: Shell): unknown[] {
  return shell
    .callsOf("core_execute")
    .map((call) => (call.payload as { command: unknown }).command);
}

async function shown(...expected: string[]) {
  await expect.poll(titles).toEqual(expected.map((id) => `Task ${id}`));
}

beforeEach(async () => {
  // Wide enough for the whole row, which the stylesheet narrows below its breakpoints.
  await setViewport(1024, 800);
  installMatchMedia(false);
  window.localStorage.clear();
});

afterEach(async () => {
  // A row still in the hand when a test failed would answer the next test's pointer events.
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", code: "Escape", bubbles: true }));
  await cleanup();
  clearMocks();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  window.localStorage.clear();
});

describe("dropping a row", () => {
  it("between two others names them as the neighbours", async () => {
    const shell = seed(["1", "2", "3", "4"]);
    await renderList();
    await shown("1", "2", "3", "4");
    await dragTo("1", "3");
    await expect.poll(() => executed(shell)).toEqual([{ type: "reorder_item", id: "1", between: ["3", "4"] }]);
    await shown("2", "3", "1", "4");
    expect(shell.state.items.map((item) => item.id)).toEqual(["2", "3", "1", "4"]);
  });

  it("at the first place uses nothing as the neighbour above", async () => {
    const shell = seed(["1", "2", "3", "4"]);
    await renderList();
    await shown("1", "2", "3", "4");
    await dragTo("4", "1");
    await expect.poll(() => executed(shell)).toEqual([{ type: "reorder_item", id: "4", between: [null, "1"] }]);
    await shown("4", "1", "2", "3");
  });

  it("at the last place uses nothing as the neighbour below when no rows follow", async () => {
    const shell = seed(["1", "2", "3", "4"]);
    await renderList();
    await shown("1", "2", "3", "4");
    await dragTo("1", "4");
    await expect.poll(() => executed(shell)).toEqual([{ type: "reorder_item", id: "1", between: ["4", null] }]);
    await shown("2", "3", "4", "1");
  });

  it("names the rows that are shown next to it, not the ones a filter hides between them", async () => {
    // Task 2 is in To do and hidden by the filter; it lies between Task 1 and Task 3 by rank.
    const shell = seed(["1", "2", "3", "4"], (id) => (id === "2" ? TODO : DOING));
    await renderList({ conditions: [{ field: "status", is: [DOING] }] });
    await shown("1", "3", "4");
    await dragTo("1", "3");
    await expect.poll(() => executed(shell)).toEqual([{ type: "reorder_item", id: "1", between: ["3", "4"] }]);
    await shown("3", "1", "4");
  });

  it("at the end of the loaded rows puts the row before the first one that is not loaded", async () => {
    const shell = seed(["1", "2", "3", "4"]);
    // Nothing asks for the next page, so the rows stay as loaded as the drop finds them.
    vi.stubGlobal(
      "IntersectionObserver",
      class {
        observe() {}
        disconnect() {}
      },
    );
    await renderList({ pageSize: 2 });
    await shown("1", "2");

    await dragTo("1", "2");
    await expect.poll(() => executed(shell)).toEqual([{ type: "reorder_item", id: "1", between: ["2", "3"] }]);
    await expect.poll(() => shell.state.items.map((item) => item.id)).toEqual(["2", "1", "3", "4"]);
  });

  it("reads the last loaded row and the one after it in one read", async () => {
    const shell = seed(["1", "2", "3", "4"]);
    vi.stubGlobal(
      "IntersectionObserver",
      class {
        observe() {}
        disconnect() {}
      },
    );
    await renderList({ pageSize: 2 });
    await shown("1", "2");
    const asked = shell.callsOf("core_query:items").length;
    await dragTo("1", "2");
    await expect.poll(() => executed(shell)).toHaveLength(1);
    const reads = shell
      .callsOf("core_query:items")
      .slice(asked)
      .map((call) => (call.payload as { query: { page: unknown } }).query.page);
    expect(reads).toContainEqual({ limit: 2, offset: 1 });
  });

  it("refuses a drop at the end of the loaded rows when a loaded row is gone, and sends nothing", async () => {
    const shell = seed(["1", "2", "3", "4"]);
    vi.stubGlobal(
      "IntersectionObserver",
      class {
        observe() {}
        disconnect() {}
      },
    );
    await renderList({ pageSize: 2 });
    await shown("1", "2");
    await dragTo("1", "2", false);
    // The last loaded row has left the project, which the list has not heard of yet: the place
    // after two rows is no longer the place after Task 2.
    shell.state.items.splice(
      shell.state.items.findIndex((item) => item.id === "2"),
      1,
    );
    fire(document, "pointerup", { x: centre(rowOf("2")).x, y: centre(rowOf("2")).y });
    await settle();

    await expect
      .element(
        page
          .getByRole("alert")
          .getByText("The items have changed since they were loaded. Try again.", { exact: true }),
      )
      .toBeInTheDocument();
    expect(executed(shell)).toEqual([]);
    await shown("1", "2");
  });

  describe("whose workspace is switched while the row below is read", () => {
    function twoWorkspaces(): Shell {
      const shell = seed(["1", "2", "3", "4"]);
      shell.state.workspaces.push({
        id: "w2",
        dir: "C:\\data\\workspaces\\w2",
        name: "Other",
        read_only: false,
        problem: null,
      });
      vi.stubGlobal(
        "IntersectionObserver",
        class {
          observe() {}
          disconnect() {}
        },
      );
      return shell;
    }

    function hold(shell: Shell, key: string): () => void {
      let release = () => {};
      shell.state.gates.set(
        key,
        new Promise<void>((resolve) => {
          release = resolve;
        }),
      );
      return () => release();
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
        "finds the list changed",
        (shell) => {
          const at = shell.state.items.findIndex((item) => item.id === "2");
          const [gone] = shell.state.items.splice(at, 1);
          // Put back, so that the next drop has the row it is dropped on.
          return () => shell.state.items.splice(at, 0, gone);
        },
      ],
    ];

    it.each(reads)("sends nothing, shows no error, and takes the next drop when the read %s", async (_name, ending) => {
      const shell = twoWorkspaces();
      await renderList({ pageSize: 2 });
      await shown("1", "2");
      const asked = shell.callsOf("core_query:items").length;
      const release = hold(shell, "core_query:items");
      await dragTo("1", "2");
      await expect.poll(() => shell.callsOf("core_query:items").length).toBeGreaterThan(asked);
      await openWorkspace("w2");
      const restore = ending(shell);
      release();

      await expect.poll(() => handles().every((grip) => !grip.disabled)).toBe(true);
      expect(executed(shell)).toEqual([]);
      await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
      await shown("1", "2");
      // The drop is not left pending: the next one is taken.
      restore?.();
      await dragTo("1", "2");
      await expect.poll(() => executed(shell).length).toBeGreaterThan(0);
    });

    it("shows no error when the command is refused as the old workspace's", async () => {
      const shell = twoWorkspaces();
      await renderList();
      await shown("1", "2", "3", "4");
      const release = hold(shell, "core_execute:reorder_item");
      await dragTo("1", "3");
      await expect.poll(() => shell.callsOf("core_execute")).toHaveLength(1);
      await openWorkspace("w2");
      shell.state.failNext.set(
        "core_execute:reorder_item",
        refuse({ kind: "workspace_changed", message: "the workspace w1 is no longer the open one" }),
      );
      release();

      await expect.poll(() => handles().every((grip) => !grip.disabled)).toBe(true);
      await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
      await shown("1", "2", "3", "4");
    });
  });

  it("sends nothing for a row dropped where it was", async () => {
    const shell = seed(["1", "2", "3"]);
    await renderList();
    await shown("1", "2", "3");
    await dragTo("2", "2");
    expect(executed(shell)).toEqual([]);
    await shown("1", "2", "3");
  });

  it("sends nothing when the drag is cancelled with Escape", async () => {
    const shell = seed(["1", "2", "3"]);
    await renderList();
    await shown("1", "2", "3");
    await dragTo("1", "3", false);
    await userEvent.keyboard("{Escape}");
    await settle();
    expect(executed(shell)).toEqual([]);
    await shown("1", "2", "3");
  });

  it("is done with the keyboard from the handle", async () => {
    const shell = seed(["1", "2", "3"]);
    await renderList();
    await shown("1", "2", "3");
    handle("1").element().focus();
    await userEvent.keyboard(" ");
    await settle();
    await userEvent.keyboard("{ArrowDown}");
    await settle();
    await userEvent.keyboard(" ");
    await settle();
    expect(executed(shell)).toEqual([{ type: "reorder_item", id: "1", between: ["2", "3"] }]);
    await shown("2", "1", "3");
  });

  it("is not a click on the row", async () => {
    seed(["1", "2"]);
    const open = vi.fn();
    await renderList({ onOpenItem: open });
    await shown("1", "2");
    await handle("1").click();
    expect(open).not.toHaveBeenCalled();
  });
});

describe("the row while the drop is on its way", () => {
  it("stays where it was dropped until the list has been read again, and takes no second drag", async () => {
    const shell = seed(["1", "2", "3"]);
    await renderList();
    await shown("1", "2", "3");
    // The list is read again only when the gate opens: until then the loaded rows are the old ones.
    let release = () => {};
    shell.state.gates.set(
      "core_query:items",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await dragTo("1", "3");
    await expect.poll(() => executed(shell)).toHaveLength(1);
    await shown("2", "3", "1");
    expect(handles().every((grip) => grip.disabled)).toBe(true);

    // A second drag while the first is on its way does nothing.
    await dragTo("2", "3");
    expect(executed(shell)).toHaveLength(1);
    await shown("2", "3", "1");

    release();
    await expect.poll(() => handles().every((grip) => !grip.disabled)).toBe(true);
    await shown("2", "3", "1");
  });
});

describe("a drop the core refuses", () => {
  it("puts the row back and shows the core's message", async () => {
    const shell = seed(["1", "2", "3"]);
    await renderList();
    await shown("1", "2", "3");
    const message = "invalid: 3 is not another item of the same project";
    shell.state.failNext.set("core_execute:reorder_item", refuse({ kind: "validation", message }));
    await dragTo("1", "3");

    await expect.element(page.getByRole("alert").getByText(message, { exact: true })).toBeInTheDocument();
    await shown("1", "2", "3");
    expect(shell.state.items.map((item) => item.id)).toEqual(["1", "2", "3"]);

    await page.getByRole("button", { name: "Dismiss" }).click();
    await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
  });

  it("says nothing about the row when it cannot be told whether it was moved", async () => {
    const shell = seed(["1", "2", "3"]);
    await renderList();
    await shown("1", "2", "3");
    shell.state.writeFails.set("core_execute:reorder_item", "unknown");
    await dragTo("1", "3");

    // What the core holds is shown, with no word that the row could not be moved.
    await shown("2", "3", "1");
    expect(page.getByRole("alert").elements()).toHaveLength(0);
  });

  it("clears the message when the next drop is sent", async () => {
    const shell = seed(["1", "2", "3"]);
    await renderList();
    await shown("1", "2", "3");
    shell.state.failNext.set(
      "core_execute:reorder_item",
      refuse({ kind: "validation", message: "invalid: no" }),
    );
    await dragTo("1", "3");
    await expect.element(page.getByRole("alert")).toBeInTheDocument();
    await dragTo("3", "1");
    await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
    await shown("3", "1", "2");
  });
});

describe("handles", () => {
  it("are on every row in manual order, and the hint is not shown", async () => {
    seed(["1", "2", "3"]);
    await renderList({ sorts: [] });
    await shown("1", "2", "3");
    expect(handles()).toHaveLength(3);
    await expect.element(page.getByText(HINT)).not.toBeInTheDocument();
  });

  it.each<[string, ListSort[]]>([
    ["a sort by the title", [{ column: "title", direction: "ascending" }]],
    ["the rank, descending", [{ column: "rank", direction: "descending" }]],
  ])("are hidden under %s, and the hint is shown", async (_name, sorts) => {
    seed(["1", "2", "3"]);
    await renderList({ sorts });
    await expect.poll(() => titles().length).toBe(3);
    expect(handles()).toHaveLength(0);
    await expect.element(page.getByRole("button", { name: /Drag to reorder/ })).not.toBeInTheDocument();
    await expect.element(page.getByText(HINT)).toBeInTheDocument();
  });

  it("are hidden with grouping active, and the hint is shown", async () => {
    seed(["1", "2", "3"]);
    await renderList({ group: "status" });
    await expect.element(page.getByText("Task 1", { exact: true })).toBeInTheDocument();
    expect(document.querySelectorAll("button[aria-label^='Drag to reorder']")).toHaveLength(0);
    await expect.element(page.getByText(HINT)).toBeInTheDocument();
  });

  it("are disabled in a read-only workspace, and a drag sends nothing", async () => {
    const shell = seed(["1", "2", "3"]);
    await renderList({ readOnly: true });
    await shown("1", "2", "3");
    expect(handles()).toHaveLength(3);
    expect(handles().every((grip) => grip.disabled)).toBe(true);
    await dragTo("1", "3");
    expect(executed(shell)).toEqual([]);
    await shown("1", "2", "3");
  });
});

describe("the list's other states", () => {
  it("renders no handles and no hint while it loads", async () => {
    const shell = seed(["1", "2"]);
    let release = () => {};
    shell.state.gates.set(
      "core_query:items",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderList();
    await expect.element(page.getByRole("columnheader", { name: "Title" })).toBeInTheDocument();
    expect(handles()).toHaveLength(0);
    expect(document.querySelectorAll("button[aria-label^='Drag to reorder']")).toHaveLength(0);
    await expect.element(page.getByText(HINT)).not.toBeInTheDocument();
    release();
    await expect.poll(() => handles().length).toBe(2);
  });

  it("renders no handles and no hint when it is empty", async () => {
    seed([]);
    await renderList();
    await expect.element(page.getByText("No items yet", { exact: true })).toBeInTheDocument();
    expect(document.querySelectorAll("button[aria-label^='Drag to reorder']")).toHaveLength(0);
    await expect.element(page.getByText(HINT)).not.toBeInTheDocument();
  });

  it("renders no handles when the items cannot be loaded", async () => {
    const shell = seed(["1"]);
    shell.state.failNext.set("core_query:items", refuse({ kind: "storage", message: "the disk is gone" }));
    await renderList();
    await expect
      .element(page.getByText("The items could not be loaded", { exact: true }))
      .toBeInTheDocument();
    expect(document.querySelectorAll("button[aria-label^='Drag to reorder']")).toHaveLength(0);
  });
});

describe("manual order", () => {
  it("is the rank, ascending, and the order when no sort is chosen", () => {
    expect(isManualOrder([])).toBe(true);
    expect(isManualOrder([{ column: "rank", direction: "ascending" }])).toBe(true);
    expect(isManualOrder([{ column: "rank", direction: "descending" }])).toBe(false);
    expect(isManualOrder([{ column: "title", direction: "ascending" }])).toBe(false);
  });
});

describe("applyReorder", () => {
  const row = (id: string) => ({ node: node(id, "task", `KEEL-${id}`, id) }) as ItemRow_Serialize;
  const rows = ["a", "b", "c"].map(row);
  const ids = (shownRows: readonly ItemRow_Serialize[]) => shownRows.map((entry) => entry.node.id);

  it("shows the row before the one it was dropped before", () => {
    expect(ids(applyReorder(rows, { id: "c", before: "a", after: null }))).toEqual(["c", "a", "b"]);
  });

  it("shows the row last when nothing follows it", () => {
    expect(ids(applyReorder(rows, { id: "a", before: null, after: "c" }))).toEqual(["b", "c", "a"]);
  });

  it("keeps a row dropped after the last loaded row before the rows that load later", () => {
    const dropped = { id: "a", before: null, after: "b" };
    expect(ids(applyReorder(["a", "b"].map(row), dropped))).toEqual(["b", "a"]);
    expect(ids(applyReorder(["a", "b", "c"].map(row), dropped))).toEqual(["b", "a", "c"]);
    expect(ids(applyReorder(["a", "b", "c", "d"].map(row), dropped))).toEqual(["b", "a", "c", "d"]);
  });

  it("shows a row dropped on its own at the start before the rows that load later", () => {
    expect(ids(applyReorder(["a", "b"].map(row), { id: "a", before: null, after: null }))).toEqual([
      "a",
      "b",
    ]);
  });

  it("shows the row last when the row it was dropped after is not there either", () => {
    expect(ids(applyReorder(rows, { id: "a", before: null, after: "gone" }))).toEqual(["b", "c", "a"]);
  });

  it("names the row it is before, whatever row it was dropped after", () => {
    expect(ids(applyReorder(rows, { id: "c", before: "a", after: "b" }))).toEqual(["c", "a", "b"]);
  });

  it("changes nothing without a drop, or for a row that is not loaded", () => {
    expect(applyReorder(rows, null)).toBe(rows);
    expect(applyReorder(rows, { id: "z", before: "a", after: null })).toBe(rows);
  });
});
