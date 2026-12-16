// The panel is a drawer and the tooltips are popups placed by the stylesheet.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import type { ReactNode } from "react";
import { cleanup } from "vitest-browser-react";
import { Board } from "@/features/board/board";
import { ItemDetailPanel } from "@/features/item-detail/panel";
import { ListView } from "@/features/list/list-view";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { answersDrawn } from "@/test/answers-drawn";
import { field, installMockCore, node, refuse, workflow } from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";

type Shell = ReturnType<typeof installMockCore>;

const TODO = "s-todo";
const STORAGE_ERROR = { kind: "storage", message: "the index could not be read" } as const;
const MISPLACED_TIP = "This item sits where the hierarchy does not allow it. Nothing was moved.";
const INCOMPLETE_TIP = "This item has no value for a required field.";
const BOTH_TIP = `${MISPLACED_TIP} ${INCOMPLETE_TIP}`;

function add(shell: Shell, id: string, kind: "task" | "subtask", title: string, values: Record<string, string>) {
  const item = node(id, kind, `KEEL-${id}`, title);
  item.status = TODO;
  item.field_values = values;
  shell.state.items.push(item);
  return item;
}

/**
 * The project `p1` with two required fields, listed Estimate first (its ID sorts after Severity's),
 * and three items: `t1` complete and in place, `s1` a subtask directly under the project
 * (misplaced), `t2` a task with no value for either field (incomplete).
 */
function seed(options: Parameters<typeof installMockCore>[0] = {}): Shell {
  const shell = installMockCore(options);
  const project = node("p1", "project", "KEEL", "Keel");
  project.workflow = "w1";
  project.enabled_fields = ["f1", "f2"];
  shell.state.projects.push(project);
  shell.state.workflows.push(
    workflow("w1", [{ id: TODO, name: "To do", category: "todo", color: "#6b7280" }]),
  );
  const severity = field("f1", "Severity", "text");
  const estimate = field("f2", "Estimate", "text");
  severity.required = true;
  estimate.required = true;
  shell.state.fields.push(estimate, severity);
  add(shell, "t1", "task", "Fine task", { f1: "high", f2: "3" });
  add(shell, "s1", "subtask", "Lost subtask", { f1: "high", f2: "3" });
  add(shell, "t2", "task", "Bare task", {});
  return shell;
}

/** A subtask directly under the project with no value for either required field: misplaced and incomplete. */
const addBoth = (shell: Shell) => add(shell, "b1", "subtask", "Doubly marked", {});

const markerCalls = (shell: Shell) =>
  shell
    .callsOf("core_query:markers")
    .map((call) => (call.payload as { query: { nodes: string[] | null } }).query.nodes)
    .filter((nodes) => nodes !== null);

/** The element of the list row or board card that holds `title`. */
function surface(title: string, slot: "row" | "card") {
  const button = [...document.querySelectorAll("button")].find((candidate) => candidate.textContent === title);
  const found = button?.closest(slot === "row" ? "[role=row]" : "[data-slot=board-card]");
  if (!found) throw new Error(`no ${slot} for ${title}`);
  return found;
}
const badgesOf = (title: string, slot: "row" | "card") =>
  [...surface(title, slot).querySelectorAll("[data-slot=marker-badges] > *")].map((badge) => badge.textContent);

function Pane({ children }: { children: ReactNode }) {
  return <div className="flex h-svh flex-col">{children}</div>;
}

const renderList = () =>
  renderWithCore(
    <Pane>
      <ListView onOpenItem={() => {}} onSortsChange={() => {}} projectId="p1" sorts={[]} />
    </Pane>,
  );

const renderBoard = (pageSize?: number) =>
  renderWithCore(
    <Pane>
      <Board onOpenItem={() => {}} pageSize={pageSize} projectId="p1" />
    </Pane>,
  );

const HINT = "Misplaced and incomplete items could not be checked.";
const hint = () => page.getByText(HINT, { exact: false });

beforeEach(async () => {
  await page.viewport(1280, 900);
  installMatchMedia(false);
  window.localStorage.clear();
});

afterEach(async () => {
  await cleanup();
  clearMocks();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  window.localStorage.clear();
});

describe("the badges on list rows", () => {
  it("mark a misplaced and an incomplete item with a tooltip, and leave the others alone", async () => {
    seed();
    await renderApp("/projects/p1/list");
    await expect.element(page.getByRole("button", { name: "Fine task", exact: true })).toBeInTheDocument();
    await expect.poll(() => badgesOf("Lost subtask", "row")).toEqual(["Misplaced"]);
    expect(badgesOf("Bare task", "row")).toEqual(["Incomplete"]);
    expect(badgesOf("Fine task", "row")).toEqual([]);

    const badge = surface("Lost subtask", "row").querySelector("[data-slot=marker-badges] > *") as HTMLElement;
    await userEvent.hover(badge);
    await expect
      .poll(() => document.querySelector("[data-slot=tooltip-popup]")?.textContent)
      .toBe(MISPLACED_TIP);
    await userEvent.unhover(badge);
    const other = surface("Bare task", "row").querySelector("[data-slot=marker-badges] > *") as HTMLElement;
    await userEvent.hover(other);
    await expect
      .poll(() => document.querySelector("[data-slot=tooltip-popup]")?.textContent)
      .toBe(INCOMPLETE_TIP);
  });

  it("show one badge for an item that is both misplaced and incomplete, and its tooltip says both", async () => {
    const shell = seed();
    addBoth(shell);
    await renderList();
    await expect.poll(() => badgesOf("Doubly marked", "row")).toEqual(["Misplaced, incomplete"]);
    const badge = surface("Doubly marked", "row").querySelector("[data-slot=marker-badges] > *") as HTMLElement;
    await userEvent.hover(badge);
    await expect
      .poll(() => document.querySelector("[data-slot=tooltip-popup]")?.textContent)
      .toBe(BOTH_TIP);
  });

  it("render the rows without badges while the markers load, and add them when they arrive", async () => {
    const shell = seed();
    let release = () => {};
    shell.state.gates.set(
      "core_query:markers",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderList();
    await expect.element(page.getByRole("button", { name: "Lost subtask", exact: true })).toBeInTheDocument();
    expect(document.querySelector("[data-slot=marker-badges]")).toBeNull();
    release();
    await expect.poll(() => badgesOf("Lost subtask", "row")).toEqual(["Misplaced"]);
  });

  it("are not drawn, and no hint is shown, when no item is marked", async () => {
    const shell = seed();
    shell.state.items.splice(1, 2);
    const { client } = await renderList();
    await expect.element(page.getByRole("button", { name: "Fine task", exact: true })).toBeInTheDocument();
    await expect.poll(() => markerCalls(shell).length).toBeGreaterThan(0);
    await answersDrawn(client);
    expect(document.querySelector("[data-slot=marker-badges]")).toBeNull();
    expect(hint().elements()).toHaveLength(0);
  });

  it("leave the rows as they are and say so when the markers cannot be read, and read them on retry", async () => {
    const shell = seed();
    shell.state.failNext.set("core_query:markers", refuse(STORAGE_ERROR));
    await renderList();
    await expect.element(hint()).toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Lost subtask", exact: true })).toBeInTheDocument();
    expect(document.querySelector("[data-slot=marker-badges]")).toBeNull();
    await page.getByRole("button", { name: "Try again" }).click();
    await expect.poll(() => badgesOf("Lost subtask", "row")).toEqual(["Misplaced"]);
    await expect.element(hint()).not.toBeInTheDocument();
  });

  it("are drawn in the sections of a grouped list from the group's own request", async () => {
    const shell = seed();
    await renderWithCore(
      <Pane>
        <ListView
          group="status"
          onOpenItem={() => {}}
          onSortsChange={() => {}}
          projectId="p1"
          sorts={[]}
        />
      </Pane>,
    );
    await expect.poll(() => badgesOf("Lost subtask", "row")).toEqual(["Misplaced"]);
    // The count query of a grouped list reads no markers; the one group asks once.
    expect(markerCalls(shell)).toEqual([["t1", "s1", "t2"]]);
  });
});

describe("the badges on board cards", () => {
  it("mark a misplaced and an incomplete card with a tooltip", async () => {
    seed();
    await renderApp("/projects/p1/board");
    await expect.element(page.getByRole("button", { name: "Fine task", exact: true })).toBeInTheDocument();
    await expect.poll(() => badgesOf("Lost subtask", "card")).toEqual(["Misplaced"]);
    expect(badgesOf("Bare task", "card")).toEqual(["Incomplete"]);
    expect(badgesOf("Fine task", "card")).toEqual([]);
    const badge = surface("Bare task", "card").querySelector("[data-slot=marker-badges] > *") as HTMLElement;
    await userEvent.hover(badge);
    await expect
      .poll(() => document.querySelector("[data-slot=tooltip-popup]")?.textContent)
      .toBe(INCOMPLETE_TIP);
  });

  it("draw the badge inside the card, in its line after the title", async () => {
    seed();
    await renderBoard();
    await expect.poll(() => badgesOf("Bare task", "card")).toEqual(["Incomplete"]);
    const card = surface("Bare task", "card");
    const item = card.querySelector("[data-slot=item-card]") as HTMLElement;
    const badge = item.querySelector("[data-slot=marker-badges]") as HTMLElement;
    expect(badge).not.toBeNull();
    expect(card.querySelectorAll("[data-slot=marker-badges]")).toHaveLength(1);
    const title = [...item.querySelectorAll("button")].find((button) => button.textContent === "Bare task");
    const box = item.getBoundingClientRect();
    const mark = badge.getBoundingClientRect();
    expect(mark.top).toBeGreaterThanOrEqual(box.top);
    expect(mark.bottom).toBeLessThanOrEqual(box.bottom);
    expect(mark.top).toBeGreaterThanOrEqual((title as HTMLElement).getBoundingClientRect().bottom);
    // The title stays the one button the board's keys find, and the badge is no control.
    expect(item.querySelectorAll(":scope > button")).toHaveLength(1);
    expect(badge.closest("button")).toBeNull();
  });

  it("show one badge for a card that is both misplaced and incomplete", async () => {
    const shell = seed();
    addBoth(shell);
    await renderBoard();
    await expect.poll(() => badgesOf("Doubly marked", "card")).toEqual(["Misplaced, incomplete"]);
    expect(surface("Doubly marked", "card").querySelectorAll("[data-slot=marker-badges]")).toHaveLength(1);
    const badge = surface("Doubly marked", "card").querySelector("[data-slot=marker-badges] > *") as HTMLElement;
    await userEvent.hover(badge);
    await expect
      .poll(() => document.querySelector("[data-slot=tooltip-popup]")?.textContent)
      .toBe(BOTH_TIP);
  });

  it("show no badge while the markers load and say so when they cannot be read", async () => {
    const shell = seed();
    shell.state.failNext.set("core_query:markers", refuse(STORAGE_ERROR));
    await renderBoard();
    await expect.element(hint()).toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Lost subtask", exact: true })).toBeInTheDocument();
    expect(document.querySelector("[data-slot=marker-badges]")).toBeNull();
    await page.getByRole("button", { name: "Try again" }).click();
    await expect.poll(() => badgesOf("Lost subtask", "card")).toEqual(["Misplaced"]);
  });

  it("drop the badge of a page whose refresh failed after an item was fixed, and keep those of the pages that were read", async () => {
    const shell = seed();
    add(shell, "t3", "task", "Fourth task", { f1: "high", f2: "3" });
    await renderBoard(2);
    await expect.element(page.getByRole("button", { name: "Lost subtask", exact: true })).toBeInTheDocument();
    await page.getByRole("button", { name: "Load more" }).click();
    await expect.element(page.getByRole("button", { name: "Fourth task", exact: true })).toBeInTheDocument();
    await expect.poll(() => badgesOf("Lost subtask", "card")).toEqual(["Misplaced"]);
    await expect.poll(() => badgesOf("Bare task", "card")).toEqual(["Incomplete"]);

    // The subtask is fixed, and the refresh of the first page (asked first) fails.
    const fixed = shell.state.items.find((item) => item.id === "s1");
    if (!fixed) throw new Error("no s1");
    fixed.kind = "task";
    shell.state.failNext.set("core_query:markers", refuse(STORAGE_ERROR));
    const before = markerCalls(shell).length;
    await shell.emitChange([{ type: "item", id: "s1" }]);
    await expect.element(hint()).toBeInTheDocument();
    await expect.poll(() => markerCalls(shell).slice(before)).toEqual([["t1", "s1"], ["t2", "t3"]]);
    // No old badge beside the hint that says the page could not be checked; the other page stays.
    expect(badgesOf("Lost subtask", "card")).toEqual([]);
    expect(badgesOf("Bare task", "card")).toEqual(["Incomplete"]);

    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(hint()).not.toBeInTheDocument();
    expect(badgesOf("Lost subtask", "card")).toEqual([]);
    expect(badgesOf("Bare task", "card")).toEqual(["Incomplete"]);
  });

  it("ask once for each loaded page, and again for every page after a change to an item", async () => {
    const shell = seed();
    add(shell, "t3", "task", "Fourth task", { f1: "high", f2: "3" });
    await renderBoard(2);
    await expect.element(page.getByRole("button", { name: "Lost subtask", exact: true })).toBeInTheDocument();
    await expect.poll(() => markerCalls(shell)).toEqual([["t1", "s1"]]);

    await page.getByRole("button", { name: "Load more" }).click();
    await expect.element(page.getByRole("button", { name: "Fourth task", exact: true })).toBeInTheDocument();
    await expect.poll(() => markerCalls(shell)).toEqual([["t1", "s1"], ["t2", "t3"]]);

    // A change that no item read depends on asks nothing.
    await shell.emitChange([{ type: "view", id: "v1" }]);
    await new Promise((resolve) => setTimeout(resolve, 100));
    expect(markerCalls(shell)).toHaveLength(2);

    await shell.emitChange([{ type: "item", id: "t3" }]);
    await expect.poll(() => markerCalls(shell).length).toBe(4);
    expect(markerCalls(shell).slice(2)).toEqual([["t1", "s1"], ["t2", "t3"]]);
  });
});

describe("the panel of a marked item", () => {
  it("shows the badge in its header and the alert of a misplaced item, and the move fixes it", async () => {
    const shell = seed();
    await renderApp("/projects/p1/list?item=s1");
    await expect.element(page.getByText("Misplaced item", { exact: true })).toBeInTheDocument();
    expect(document.querySelector("[data-slot=item-panel-bar] [data-slot=marker-badges]")?.textContent).toBe(
      "Misplaced",
    );
    // Nothing moves by itself.
    expect(shell.callsOf("core_execute:move_item")).toHaveLength(0);

    await page.getByRole("button", { name: "Move…", exact: true }).click();
    const picker = page.getByRole("group", { name: "Move item" }).getByRole("combobox", { name: "Parent" });
    await expect.element(picker).toBeInTheDocument();
    await picker.click();
    await page.getByRole("option", { name: "KEEL-t1 Fine task", exact: true }).click();

    expect(shell.callsOf("core_execute:move_item").map((call) => (call.payload as { command: unknown }).command)).toEqual([
      { type: "move_item", id: "s1", new_parent: "t1", place: { type: "last" } },
    ]);
    await expect.element(page.getByText("Misplaced item", { exact: true })).not.toBeInTheDocument();
    // The badge is gone from the panel's header and the list's row; the other item's stays.
    await expect
      .poll(() => [...document.querySelectorAll("[data-slot=marker-badges]")].map((badge) => badge.textContent))
      .toEqual(["Incomplete"]);
  });

  it("shows one badge for an item that is both, and both alerts with both fixes", async () => {
    const shell = seed();
    addBoth(shell);
    await renderApp("/projects/p1/list?item=b1");
    await expect.element(page.getByText("Misplaced item", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText("Incomplete item", { exact: true })).toBeInTheDocument();
    expect(
      [...document.querySelectorAll("[data-slot=item-panel-bar] [data-slot=marker-badges] > *")].map(
        (badge) => badge.textContent,
      ),
    ).toEqual(["Misplaced, incomplete"]);
    await expect.element(page.getByRole("button", { name: "Move…", exact: true })).toBeEnabled();
    const fill = page.getByRole("button", { name: "Fill in Estimate", exact: true });
    await expect.element(fill).toBeEnabled();
    await expect.poll(() => document.querySelector("[data-field=f2]")).not.toBeNull();
    await fill.click();
    await expect
      .poll(() => document.activeElement?.closest("[data-field]")?.getAttribute("data-field"))
      .toBe("f2");
  });

  it("shows the refusal of the move and keeps the alert", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_execute:move_item",
      refuse({ kind: "validation", message: "invalid: a Subtask cannot be placed under a Task here" }),
    );
    await renderApp("/projects/p1/list?item=s1");
    await page.getByRole("button", { name: "Move…", exact: true }).click();
    await page.getByRole("group", { name: "Move item" }).getByRole("combobox", { name: "Parent" }).click();
    await page.getByRole("option", { name: "KEEL-t1 Fine task", exact: true }).click();
    await expect
      .element(page.getByText("invalid: a Subtask cannot be placed under a Task here", { exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByText("Misplaced item", { exact: true })).toBeInTheDocument();
  });

  it("does not offer the move in a read-only workspace", async () => {
    seed({ readOnly: true });
    await renderApp("/projects/p1/list?item=s1");
    await expect.element(page.getByText("Misplaced item", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Move…", exact: true })).toBeDisabled();
  });

  it("lists the required fields without a value and moves the focus to the first one shown", async () => {
    const core = seed();
    await renderApp("/projects/p1/list?item=t2");
    await expect.element(page.getByText("Incomplete item", { exact: true })).toBeInTheDocument();
    // The fields in the order of the Fields section, not of their IDs.
    await expect
      .element(page.getByText("These required fields have no value: Estimate, Severity.", { exact: false }))
      .toBeInTheDocument();
    expect(document.querySelector("[data-slot=item-panel-bar] [data-slot=marker-badges]")?.textContent).toBe(
      "Incomplete",
    );
    const fill = page.getByRole("button", { name: "Fill in Estimate", exact: true });
    await expect.poll(() => document.querySelector("[data-field=f2]")).not.toBeNull();
    await fill.click();
    await expect
      .poll(() => document.activeElement?.closest("[data-field]")?.getAttribute("data-field"))
      .toBe("f2");
    expect(core.callsOf("core_execute:set_field_value")).toHaveLength(0);
  });

  it("shows no alert and no badge for an item that is in place and complete", async () => {
    const core = seed();
    const { client } = await renderApp("/projects/p1/list?item=t1");
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Fine task");
    await expect.poll(() => markerCalls(core).some((nodes) => nodes?.join() === "t1")).toBe(true);
    await answersDrawn(client);
    expect(document.querySelector("[data-slot=item-marker-alerts]")).toBeNull();
    expect(document.querySelector("[data-slot=item-panel-bar] [data-slot=marker-badges]")).toBeNull();
  });

  it("keeps the panel and says so when the markers cannot be read", async () => {
    const shell = seed();
    await renderWithCore(<ItemDetailPanel itemId="s1" onClose={() => {}} />);
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Lost subtask");
    await expect.element(page.getByText("Misplaced item", { exact: true })).toBeInTheDocument();
    await cleanup();
    shell.state.failNext.set("core_query:markers", refuse(STORAGE_ERROR));
    await renderWithCore(<ItemDetailPanel itemId="s1" onClose={() => {}} />);
    await expect.element(hint()).toBeInTheDocument();
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Lost subtask");
    expect(document.querySelector("[data-slot=item-marker-alerts]")).toBeNull();
  });
});
