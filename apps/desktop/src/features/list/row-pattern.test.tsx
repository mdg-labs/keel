// The guide's row pattern (docs/design.md section 6.3) is drawn by the stylesheet: sizes, sticky
// lines and the states of a row are read from the computed styles.
import { clearMocks } from "@tauri-apps/api/mocks";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import { localToday } from "@/features/filters/ast";
import type { GroupBy } from "@/features/filters/url";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node, person, refuse, workflow } from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
import { ListView } from "./list-view";

type Shell = ReturnType<typeof installMockCore>;

const TODO = "s-todo";
const DOING = "s-doing";
const DONE = "s-done";

/** A shell with the project `p1`, a three-status workflow, three people and `todo` tasks in To do. */
function seed(todo: number): Shell {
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
  shell.state.people.push(
    person("u1", "Ada Lovelace"),
    person("u2", "Bob Builder"),
    person("u3", "Cy Young"),
    person("u4", "Di Prince"),
  );
  for (let index = 1; index <= todo; index += 1) {
    const item = node(`t${index}`, "task", `KEEL-${index}`, `Todo ${index}`);
    item.status = TODO;
    shell.state.items.push(item);
  }
  const doing = node("d1", "task", "KEEL-90", "Doing one");
  doing.status = DOING;
  shell.state.items.push(doing);
  return shell;
}

/** A window-high flex column, as the app's frame gives a view its pane. */
function Pane({ children }: { children: ReactNode }) {
  return <div className="flex h-svh flex-col">{children}</div>;
}

async function renderList(options: { group?: GroupBy; openItem?: string; pageSize?: number } = {}) {
  await renderWithCore(
    <Pane>
      <ListView
        group={options.group ?? null}
        onOpenItem={vi.fn()}
        onSortsChange={vi.fn()}
        openItem={options.openItem}
        pageSize={options.pageSize}
        projectId="p1"
        sorts={[]}
      />
    </Pane>,
  );
}

const scroller = () => document.querySelector("[data-testid=list-scroller]") as HTMLElement;
const itemRows = () =>
  [...document.querySelectorAll<HTMLElement>("[role=row][class*=cursor-pointer]")];
const rect = (element: Element) => element.getBoundingClientRect();

/** The computed colour a token resolves to, read off a probe so that colour spaces compare equal. */
function tokenColor(token: string): string {
  const probe = document.createElement("div");
  probe.style.backgroundColor = `var(--${token})`;
  document.body.append(probe);
  const color = getComputedStyle(probe).backgroundColor;
  probe.remove();
  return color;
}

beforeEach(async () => {
  await page.viewport(1024, 800);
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

describe("a row", () => {
  it("is 36 px high with a hairline below, and its zones line up across rows", async () => {
    const shell = seed(2);
    shell.state.items[0]!.priority = "high";
    shell.state.items[1]!.assignees = ["u1", "u2", "u3", "u4"];
    await renderList();
    await expect.element(page.getByRole("button", { name: "Todo 2" })).toBeInTheDocument();
    const [first, second] = itemRows() as [HTMLElement, HTMLElement];
    for (const row of [first, second]) {
      expect(rect(row).height).toBe(36);
      expect(getComputedStyle(row).borderBottomWidth).toBe("1px");
    }
    const lefts = (row: HTMLElement) =>
      [...row.querySelectorAll("[role=cell]")].map((cell) => rect(cell).left);
    expect(lefts(first)).toEqual(lefts(second));
    // Zones do not overlap: each starts where the one before it ended or later.
    const zones = [...first.querySelectorAll("[role=cell]")].map(rect);
    for (let index = 1; index < zones.length; index += 1) {
      expect(zones[index]!.left).toBeGreaterThanOrEqual(zones[index - 1]!.right);
    }
    // Avatars are 20 px, with "+n" after three, and nobody is the dashed empty avatar.
    const people = second.querySelectorAll<HTMLElement>("[data-slot=avatar-mark]");
    expect(people).toHaveLength(3);
    expect(rect(people[0]!).width).toBe(20);
    expect(second.querySelector("[data-slot=avatar-more]")?.textContent).toBe("+1");
    expect(first.querySelector("[data-slot=avatar-empty]")).not.toBeNull();
  });

  it("draws the kind as an icon and the priority as a mark, both named, with no kind badge", async () => {
    const shell = seed(1);
    shell.state.items[0]!.priority = "urgent";
    shell.state.items.push(node("e1", "epic", "KEEL-91", "An epic"));
    await renderList();
    await expect.element(page.getByRole("button", { name: "Todo 1" })).toBeInTheDocument();
    const row = page.getByRole("row", { name: /KEEL-1 / });
    await expect.element(row.getByRole("img", { name: "Task", exact: true })).toBeInTheDocument();
    await expect.element(row.getByRole("img", { name: "Urgent priority" })).toBeInTheDocument();
    expect(document.querySelector("[data-slot=badge]")).toBeNull();
    await expect
      .element(page.getByRole("row", { name: /KEEL-91/ }).getByRole("img", { name: "Epic", exact: true }))
      .toBeInTheDocument();
  });

  it("shows --accent on hover, --brand-subtle when its item is open and the inset brand ring for keyboard focus", async () => {
    seed(2);
    await renderList({ openItem: "t2" });
    await expect.element(page.getByRole("button", { name: "Todo 2" })).toBeInTheDocument();
    const [first, second] = itemRows() as [HTMLElement, HTMLElement];
    expect(getComputedStyle(first).backgroundColor).not.toBe(tokenColor("accent"));
    expect(getComputedStyle(second).backgroundColor).toBe(tokenColor("brand-subtle"));
    expect(second.getAttribute("aria-selected")).toBe("true");
    expect(first.getAttribute("aria-selected")).toBeNull();

    await page.getByRole("row", { name: /KEEL-1 / }).getByText("KEEL-1", { exact: true }).hover();
    await expect.poll(() => getComputedStyle(first).backgroundColor).toBe(tokenColor("accent"));
    // An open row stays distinguishable from a hovered one.
    await page.getByRole("row", { name: /KEEL-2 / }).getByText("KEEL-2", { exact: true }).hover();
    expect(getComputedStyle(second).backgroundColor).toBe(tokenColor("brand-subtle"));

    expect(getComputedStyle(first).boxShadow).toBe("none");
    (page.getByRole("button", { name: "Todo 1" }).element() as HTMLElement).focus();
    const ring = getComputedStyle(first).boxShadow;
    expect(ring).toContain("inset");
    expect(ring).toContain("2px");
  });

  it("shows an overdue due date in the overdue colour, and a done one in the chip colour", async () => {
    const shell = seed(2);
    const [late, done] = shell.state.items as [(typeof shell.state.items)[0], (typeof shell.state.items)[0]];
    late.due_date = "2020-01-02";
    done.due_date = "2020-01-02";
    done.status = DONE;
    const future = node("f1", "task", "KEEL-92", "Future");
    future.status = TODO;
    future.due_date = `${Number(localToday().slice(0, 4)) + 1}-06-01`;
    shell.state.items.push(future);
    await renderList();
    await expect.element(page.getByRole("button", { name: "Todo 1" })).toBeInTheDocument();
    const due = (key: string) =>
      page
        .getByRole("row", { name: new RegExp(`${key} `) })
        .element()
        .querySelector("button[aria-label^='Due date']") as HTMLElement;
    expect(getComputedStyle(due("KEEL-1")).color).toBe(tokenColor("overdue"));
    expect(getComputedStyle(due("KEEL-2")).color).not.toBe(tokenColor("overdue"));
    expect(getComputedStyle(due("KEEL-92")).color).not.toBe(tokenColor("overdue"));
  });
});

describe("a relative due date", () => {
  it("keeps the overdue colour of a past day whatever its label says", async () => {
    vi.useFakeTimers({ now: new Date(2026, 3, 5, 12, 0, 0), toFake: ["Date"] });
    const shell = seed(2);
    const [late, soon] = shell.state.items as [(typeof shell.state.items)[0], (typeof shell.state.items)[0]];
    late.due_date = "2026-04-02";
    soon.due_date = "2026-04-06";
    await renderList();
    await expect.element(page.getByRole("button", { name: "Todo 1" })).toBeInTheDocument();
    const due = (key: string) =>
      page
        .getByRole("row", { name: new RegExp(`${key} `) })
        .element()
        .querySelector("button[aria-label^='Due date']") as HTMLElement;
    expect(due("KEEL-1").textContent).toBe("3 days ago");
    expect(getComputedStyle(due("KEEL-1")).color).toBe(tokenColor("overdue"));
    expect(due("KEEL-2").textContent).toBe("Tomorrow");
    expect(getComputedStyle(due("KEEL-2")).color).not.toBe(tokenColor("overdue"));
  });
});

describe("a refused edit", () => {
  it.each([
    ["Due date: Apr 2, 2026", "update_item", "Clear due date"],
    ["Assignees: Ada Lovelace", "set_assignees", "Bob Builder"],
  ] as const)("shows the message of the %s cell inside the pane", async (cell, command, pick) => {
    const shell = seed(1);
    shell.state.items[0]!.due_date = "2026-04-02";
    shell.state.items[0]!.assignees = ["u1"];
    await renderApp("/projects/p1/list");
    await expect.element(page.getByRole("button", { name: "Todo 1", exact: true })).toBeInTheDocument();
    const message = "invalid: the edit is refused for a reason that takes a few words to say";
    shell.state.failNext.set(`core_execute:${command}`, refuse({ kind: "validation", message }));
    await page.getByRole("button", { name: cell, exact: true }).click();
    await (pick === "Clear due date"
      ? page.getByRole("button", { name: pick })
      : page.getByRole("option", { name: pick, exact: true })
    ).click();
    await expect.element(page.getByRole("alert")).toHaveTextContent(message);
    const alert = rect(page.getByRole("alert").element());
    const pane = rect(scroller());
    expect(alert.right).toBeLessThanOrEqual(pane.right);
    expect(alert.left).toBeGreaterThanOrEqual(pane.left);
    // The row is the last one, and the message under it is not cut off by the pane's bottom edge.
    expect(alert.bottom).toBeLessThanOrEqual(pane.bottom);
    expect(scroller().scrollWidth).toBeLessThanOrEqual(scroller().clientWidth);
  });
});

describe("a refused edit among other rows", () => {
  /** Refuses the due date edit of the row of `key`: opens the calendar and clears the date. */
  async function refuseDue(shell: Shell, key: string, message: string) {
    shell.state.failNext.set("core_execute:update_item", refuse({ kind: "validation", message }));
    await page
      .getByRole("row", { name: new RegExp(`${key} `) })
      .getByRole("button", { name: /^Due date/ })
      .click();
    await page.getByRole("button", { name: "Clear due date" }).click();
    await expect.element(page.getByText(message, { exact: true })).toBeInTheDocument();
    // The calendar has closed, so the next edit finds one editor only.
    await expect.element(page.getByRole("button", { name: "Clear due date" })).not.toBeInTheDocument();
  }

  function seedRows(): Shell {
    const shell = seed(3);
    for (const item of shell.state.items.slice(0, 3)) {
      item.due_date = "2026-04-02";
      item.assignees = ["u1"];
    }
    return shell;
  }

  const rowOf = (key: string) => page.getByRole("row", { name: new RegExp(`${key} `) }).element();
  const buttonOf = (key: string, name: RegExp) =>
    page.getByRole("row", { name: new RegExp(`${key} `) }).getByRole("button", { name }).element();
  const centre = (element: Element) => {
    const box = rect(element);
    return document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2);
  };

  it("pushes the rows below down instead of covering their cells, which stay clickable", async () => {
    const shell = seedRows();
    await renderApp("/projects/p1/list");
    await expect.element(page.getByRole("button", { name: "Todo 3", exact: true })).toBeInTheDocument();
    const before = rect(rowOf("KEEL-2")).top;
    const message = "invalid: the edit is refused for a reason that takes a good many words to say, so that it wraps";
    await refuseDue(shell, "KEEL-1", message);

    const alert = rect(page.getByRole("alert").element());
    expect(rect(rowOf("KEEL-2")).top).toBeGreaterThanOrEqual(alert.bottom);
    expect(rect(rowOf("KEEL-2")).top).toBeGreaterThan(before);
    expect(rect(rowOf("KEEL-2")).height).toBe(36);
    expect(alert.right).toBeLessThanOrEqual(rect(scroller()).right);
    expect(scroller().scrollWidth).toBeLessThanOrEqual(scroller().clientWidth);
    for (const name of [/^Due date/, /^Assignees/]) {
      const button = buttonOf("KEEL-2", name);
      expect(button.contains(centre(button))).toBe(true);
    }
    await page.getByRole("row", { name: /KEEL-2 / }).getByRole("button", { name: /^Due date/ }).click();
    await expect.element(page.getByRole("button", { name: "Clear due date" })).toBeInTheDocument();
  });

  it("shows two refusals in full, one under each row, and a refusal on the last row stays above the Add item row", async () => {
    const shell = seedRows();
    await renderApp("/projects/p1/list");
    await expect.element(page.getByRole("button", { name: "Todo 3", exact: true })).toBeInTheDocument();
    await refuseDue(shell, "KEEL-1", "invalid: the first is refused");
    await refuseDue(shell, "KEEL-3", "invalid: the last is refused");
    const [first, last] = page.getByRole("alert").elements().map(rect) as [DOMRect, DOMRect];
    expect(first.bottom).toBeLessThanOrEqual(rect(rowOf("KEEL-2")).top);
    expect(rect(rowOf("KEEL-2")).bottom).toBeLessThanOrEqual(rect(rowOf("KEEL-3")).top + 1);
    const add = rect(
      page.getByRole("textbox", { name: "New task title", exact: true }).element().closest("[role=row]")!,
    );
    expect(last.bottom).toBeLessThanOrEqual(add.top);
    // Under the row's 36 px (the hairline below it is the row's last pixel).
    expect(last.top).toBeGreaterThanOrEqual(rect(rowOf("KEEL-3")).top + 35);
  });
});

describe("the column-name line", () => {
  it("is 28 px in Small and muted, sticky at the top of the scrolling pane, and names every zone", async () => {
    seed(40);
    await renderList();
    await expect.element(page.getByRole("button", { name: "Todo 1" })).toBeInTheDocument();
    const line = document.querySelector("[role=row]") as HTMLElement;
    expect(line.querySelector("[role=columnheader]")).not.toBeNull();
    expect(rect(line).height).toBe(28);
    expect(getComputedStyle(line).fontSize).toBe("12px");
    expect(getComputedStyle(line).position).toBe("sticky");
    const names = [...line.querySelectorAll("[role=columnheader]")].map(
      (header) => header.querySelector("[aria-label]")?.getAttribute("aria-label") ?? header.textContent,
    );
    expect(names).toEqual(["Priority", "Key", "Kind", "Title", "Status", "Assignees", "Start", "Due"]);

    scroller().scrollTop = 400;
    await expect.poll(() => scroller().scrollTop).toBe(400);
    expect(rect(line).top).toBe(rect(scroller()).top);
  });

  it("has icon-only headers for priority and kind, each with a tooltip", async () => {
    seed(1);
    await renderList();
    const priority = page.getByRole("button", { name: "Priority", exact: true });
    await expect.element(priority).toBeInTheDocument();
    await priority.hover();
    await expect
      .poll(() => document.querySelector("[data-slot=tooltip-popup]")?.textContent)
      .toBe("Priority");
    await userEvent.unhover(priority);
    const kind = page.getByRole("img", { name: "Kind", exact: true });
    await kind.hover();
    await expect
      .poll(() => document.querySelector("[data-slot=tooltip-popup]")?.textContent)
      .toBe("Kind");
  });

  it("marks the sorted column with aria-sort and the others as unsorted", async () => {
    seed(1);
    await renderList();
    await expect.element(page.getByRole("button", { name: "Todo 1" })).toBeInTheDocument();
    const headers = [...document.querySelectorAll("[role=columnheader]")];
    const sorts = headers.map((header) => header.getAttribute("aria-sort"));
    // Priority, Key, Kind, Title, Status, Assignees, Start, Due: the default order is the tree's (Key).
    expect(sorts).toEqual(["none", "ascending", null, "none", "none", null, "none", "none"]);
  });
});

describe("the pane", () => {
  it("fills the window below the toolbar and scrolls inside itself, not the page", async () => {
    seed(60);
    await renderApp("/projects/p1/list");
    await expect.element(page.getByRole("button", { name: "Todo 1", exact: true })).toBeInTheDocument();
    const list = scroller();
    expect(list.scrollHeight).toBeGreaterThan(list.clientHeight);
    expect(rect(list).bottom).toBeLessThanOrEqual(window.innerHeight);
    list.scrollTop = 500;
    await expect.poll(() => list.scrollTop).toBe(500);
    expect(document.documentElement.scrollTop).toBe(0);
    expect(document.documentElement.scrollHeight).toBeLessThanOrEqual(window.innerHeight);
  });

  it("gives the title the shrinking and hides the start date in a narrow pane, showing it in a wide one", async () => {
    const shell = seed(1);
    shell.state.items[0]!.start_date = "2026-03-04";
    await renderApp("/projects/p1/list");
    await expect.element(page.getByRole("button", { name: "Todo 1", exact: true })).toBeInTheDocument();
    const row = () => itemRows()[0] as HTMLElement;
    const title = () => row().querySelector("[role=cell]:nth-child(4)") as HTMLElement;
    const start = () => row().querySelector("[role=cell]:nth-child(7)") as HTMLElement;
    expect(rect(title()).width).toBeGreaterThan(100);
    expect(getComputedStyle(start()).display).toBe("none");
    expect(row().scrollWidth).toBeLessThanOrEqual(row().clientWidth);

    await page.viewport(1600, 800);
    await expect.poll(() => getComputedStyle(start()).display).not.toBe("none");
    expect(rect(start()).width).toBeGreaterThan(0);
    expect(rect(title()).width).toBeGreaterThan(200);
    const zones = [...row().querySelectorAll("[role=cell]")].map(rect);
    for (let index = 1; index < zones.length; index += 1) {
      expect(zones[index]!.left).toBeGreaterThanOrEqual(zones[index - 1]!.right);
    }
  });
});

describe("a grouped list", () => {
  it("has a 32 px sunken header per group, sticky under the column names, with its mark, name, count and add button", async () => {
    seed(40);
    await renderList({ group: "status", pageSize: 100 });
    await expect.element(page.getByRole("heading", { name: "To do" })).toBeInTheDocument();
    const header = document.querySelector("[data-testid=list-group] [role=row]") as HTMLElement;
    expect(rect(header).height).toBe(32);
    expect(getComputedStyle(header).backgroundColor).toBe(tokenColor("surface-sunken"));
    expect(getComputedStyle(header).position).toBe("sticky");
    expect(header.querySelector("[data-slot=status-mark]")).not.toBeNull();
    expect(header.querySelector("[data-slot=count]")?.textContent).toBe("40");
    await expect
      .element(page.getByRole("button", { name: "Add item to To do", exact: true }))
      .toBeInTheDocument();

    scroller().scrollTop = 200;
    await expect.poll(() => scroller().scrollTop).toBe(200);
    expect(rect(header).top - rect(scroller()).top).toBe(28);
  });

  it("keeps the row the keyboard moves up to below the column names and the group header", async () => {
    seed(40);
    await renderList({ group: "status", pageSize: 100 });
    await expect.element(page.getByRole("heading", { name: "To do" })).toBeInTheDocument();
    const names = document.querySelector("[role=row]") as HTMLElement;
    const group = document.querySelector("[data-testid=list-group]") as HTMLElement;
    const header = group.querySelector("[role=row]") as HTMLElement;
    const rows = [...group.querySelectorAll<HTMLElement>("[data-item-id]")];
    expect(rows).toHaveLength(40);
    const titleOf = (index: number) => rows[index]!.querySelector<HTMLElement>("[data-row-focus]")!;
    titleOf(39).focus();
    await expect.poll(() => document.activeElement).toBe(titleOf(39));
    let scrolled = 0;
    for (let index = 38; index >= 5; index -= 1) {
      const before = scroller().scrollTop;
      await userEvent.keyboard("{ArrowUp}");
      await expect.poll(() => document.activeElement).toBe(titleOf(index));
      if (scroller().scrollTop < before) scrolled += 1;
      // Under the column names (28 px) and the group header (32 px) that stick above the rows.
      expect(rect(rows[index]!).top, `row ${index + 1}`).toBeGreaterThanOrEqual(
        Math.max(rect(names).bottom, rect(header).bottom) - 0.5,
      );
    }
    // The pane did scroll while the focus went up, and the header was stuck under the names then.
    expect(scrolled).toBeGreaterThan(3);
    expect(rect(header).top - rect(scroller()).top).toBe(28);
    expect(rect(header).bottom - rect(scroller()).top).toBe(60);
  });

  it("keeps every control reached with Shift+Tab and Tab below the column names and the group header", async () => {
    seed(30);
    await renderList({ group: "status", pageSize: 100 });
    await expect.element(page.getByRole("heading", { name: "To do" })).toBeInTheDocument();
    const names = document.querySelector("[role=row]") as HTMLElement;
    const group = document.querySelector("[data-testid=list-group]") as HTMLElement;
    const header = group.querySelector("[role=row]") as HTMLElement;
    const rows = [...group.querySelectorAll<HTMLElement>("[data-item-id]")];
    expect(rows).toHaveLength(30);
    const titleOf = (index: number) => rows[index]!.querySelector<HTMLElement>("[data-row-focus]")!;
    // Presses Tab until the focus leaves the rows, checking each element that has it on the way.
    const tabThrough = async (back: boolean) => {
      let stops = 0;
      for (let press = 0; press < 1000; press += 1) {
        await userEvent.keyboard(back ? "{Shift>}{Tab}{/Shift}" : "{Tab}");
        const active = document.activeElement as HTMLElement;
        const row = active.closest("[data-item-id]");
        if (!row || !group.contains(row)) break;
        stops += 1;
        const label = `${row.getAttribute("data-item-id")} ${active.getAttribute("aria-label") ?? active.textContent}`;
        expect(rect(active).top, label).toBeGreaterThanOrEqual(
          Math.max(rect(names).bottom, rect(header).bottom) - 0.5,
        );
        expect(rect(active).bottom, label).toBeLessThanOrEqual(rect(scroller()).bottom + 0.5);
      }
      return stops;
    };
    titleOf(29).focus();
    await expect.poll(() => document.activeElement).toBe(titleOf(29));
    expect(scroller().scrollTop).toBeGreaterThan(0);

    expect(await tabThrough(true)).toBeGreaterThan(29 * 4);
    // The focus is on the group's header now, which sticks under the column names.
    expect(rect(header).top - rect(scroller()).top).toBe(28);
    titleOf(0).focus();
    await expect.poll(() => document.activeElement).toBe(titleOf(0));
    expect(await tabThrough(false)).toBeGreaterThan(29 * 4);
    expect(scroller().scrollTop).toBeGreaterThan(0);
  }, 60_000);

  it("does not scroll the pane when the focus comes to the group's header", async () => {
    seed(40);
    await renderList({ group: "status", pageSize: 100 });
    await expect.element(page.getByRole("heading", { name: "To do" })).toBeInTheDocument();
    const group = document.querySelector("[data-testid=list-group]") as HTMLElement;
    const header = group.querySelector("[role=row]") as HTMLElement;
    scroller().scrollTop = 600;
    await expect.poll(() => scroller().scrollTop).toBe(600);
    expect(rect(header).top - rect(scroller()).top).toBe(28);
    const toggle = page.getByRole("button", { name: "Collapse To do", exact: true });
    toggle.element().focus();
    await expect.poll(() => document.activeElement).toBe(toggle.element());
    await userEvent.keyboard("{Tab}");
    await expect
      .element(page.getByRole("button", { name: "Add item to To do", exact: true }))
      .toHaveFocus();
    await new Promise((resolve) => setTimeout(resolve, 150));
    expect(scroller().scrollTop).toBe(600);
  });

  it("collapses a group on this device without a query or a URL change, and expands it again", async () => {
    const shell = seed(3);
    await renderList({ group: "status" });
    await expect.element(page.getByRole("button", { name: "Todo 3" })).toBeInTheDocument();
    const queries = shell.callsOf("core_query:items").length;

    await page.getByRole("button", { name: "Collapse To do", exact: true }).click();
    await expect.element(page.getByRole("button", { name: "Todo 1" })).not.toBeInTheDocument();
    await expect
      .element(page.getByRole("button", { name: "Expand To do", exact: true }))
      .toHaveAttribute("aria-expanded", "false");
    // The other group is untouched, and the header still counts the group's items.
    await expect.element(page.getByRole("button", { name: "Doing one" })).toBeInTheDocument();
    expect(document.querySelector("[data-slot=count]")?.textContent).toBe("3");
    expect(JSON.parse(window.localStorage.getItem("keel.list-collapsed.p1") ?? "[]")).toEqual([
      `status:${TODO}`,
    ]);
    expect(shell.callsOf("core_query:items")).toHaveLength(queries);

    await page.getByRole("button", { name: "Expand To do", exact: true }).click();
    await expect.element(page.getByRole("button", { name: "Todo 1" })).toBeInTheDocument();
    expect(JSON.parse(window.localStorage.getItem("keel.list-collapsed.p1") ?? "[]")).toEqual([]);
  });

  it("starts with the groups collapsed that were left collapsed on this device", async () => {
    seed(3);
    window.localStorage.setItem("keel.list-collapsed.p1", JSON.stringify([`status:${TODO}`]));
    await renderList({ group: "status" });
    await expect.element(page.getByRole("button", { name: "Doing one" })).toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Todo 1" })).not.toBeInTheDocument();
  });

  it("focuses the group's Add item row from the header's add button, opening a collapsed group first", async () => {
    seed(2);
    await renderList({ group: "status" });
    await expect.element(page.getByRole("button", { name: "Todo 1" })).toBeInTheDocument();
    await page.getByRole("button", { name: "Add item to In progress", exact: true }).hover();
    await expect
      .poll(() => document.querySelector("[data-slot=tooltip-popup]")?.textContent)
      .toBe("Add item to In progress");
    await page.getByRole("button", { name: "Add item to In progress", exact: true }).click();
    await expect
      .element(page.getByRole("textbox", { name: "New task title in In progress" }))
      .toHaveFocus();

    await page.getByRole("button", { name: "Collapse To do", exact: true }).click();
    await expect.element(page.getByRole("button", { name: "Todo 1" })).not.toBeInTheDocument();
    await page.getByRole("button", { name: "Add item to To do", exact: true }).click();
    await expect.element(page.getByRole("textbox", { name: "New task title in To do" })).toHaveFocus();
    await expect.element(page.getByRole("button", { name: "Todo 1" })).toBeInTheDocument();
  });

  it("creates from a group's Add item row with the group's value", async () => {
    const shell = seed(1);
    await renderList({ group: "status" });
    const input = page.getByRole("textbox", { name: "New task title in In progress" });
    await input.fill("Already started");
    await userEvent.keyboard("{Enter}");
    await expect
      .poll(() =>
        shell
          .callsOf("core_execute:create_item")
          .map((call) => (call.payload as { command: unknown }).command),
      )
      .toEqual([
        { type: "create_item", kind: "task", parent: "p1", title: "Already started", status: DOING },
      ]);
  });

  it("adds the Add item row in the row's metrics, with a plus icon and placeholder text", async () => {
    seed(1);
    await renderList();
    const input = page.getByRole("textbox", { name: "New task title", exact: true });
    await expect.element(input).toBeInTheDocument();
    const row = input.element().closest("[role=row]") as HTMLElement;
    expect(rect(row).height).toBe(36);
    expect(input.element().getAttribute("placeholder")).toBe("Add item");
    // The plus icon is the button that adds, named and with a tooltip.
    expect(row.querySelectorAll("button")).toHaveLength(1);
    expect(row.querySelector("button svg")).not.toBeNull();
    await expect.element(page.getByRole("button", { name: "Add task", exact: true })).toBeInTheDocument();
  });
});

describe("the list's states", () => {
  it("says no item matches, apart from there being none, and offers Clear filters", async () => {
    const shell = seed(0);
    shell.state.items.length = 0;
    const onClearFilters = vi.fn();
    await renderWithCore(
      <Pane>
        <ListView
          conditions={[{ field: "status", is: [DONE] }]}
          onClearFilters={onClearFilters}
          onOpenItem={vi.fn()}
          onSortsChange={vi.fn()}
          projectId="p1"
          sorts={[]}
        />
      </Pane>,
    );
    await expect.element(page.getByText("No items match", { exact: true })).toBeInTheDocument();
    expect(page.getByText("No items yet").elements()).toHaveLength(0);
    await page.getByRole("button", { name: "Clear filters" }).click();
    expect(onClearFilters).toHaveBeenCalledOnce();
    // The Add item row is still there.
    await expect.element(page.getByRole("textbox", { name: "New task title" })).toBeInTheDocument();
  });

  it("draws skeleton rows in the row's metrics only after 200 ms", async () => {
    const shell = seed(1);
    shell.state.gates.set("core_query:items", new Promise<void>(() => {}));
    await renderWithCore(
      <Pane>
        <ListView onOpenItem={vi.fn()} onSortsChange={vi.fn()} projectId="p1" sorts={[]} />
      </Pane>,
    );
    expect(document.querySelector("[data-slot=skeleton]")).toBeNull();
    await expect.element(page.getByRole("status", { name: "Loading items" })).toBeInTheDocument();
    const rows = document.querySelectorAll("[role=status] > div");
    expect(rows.length).toBeGreaterThan(0);
    expect(rect(rows[0]!).height).toBe(36);
  });

  it("offers an action in the empty project that focuses the Add item row", async () => {
    const shell = seed(0);
    shell.state.items.length = 0;
    await renderList();
    await expect.element(page.getByText("No items yet", { exact: true })).toBeInTheDocument();
    await page.getByRole("button", { name: "Add item", exact: true }).click();
    await expect.element(page.getByRole("textbox", { name: "New task title" })).toHaveFocus();
  });
});
