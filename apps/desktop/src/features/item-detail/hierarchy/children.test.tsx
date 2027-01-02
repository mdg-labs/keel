// The drawer, the create dialog and the parent list are placed by the stylesheet.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import type { ItemDetail_Serialize } from "@/lib/bindings.gen";
import { installMatchMedia } from "@/test/match-media";
import { field, PERSON } from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
import { ChildrenSection } from "./children";
import { openPanel, REFUSALS, seed } from "./test-harness";

/** The keys of the child items shown, in order. */
const children = () =>
  [...document.querySelectorAll("[data-slot=item-detail-hierarchy] ul li")].map(
    (row) => row.querySelector("span.font-mono")?.textContent,
  );

beforeEach(() => {
  installMatchMedia(false);
});

afterEach(async () => {
  await cleanup();
  clearMocks();
  vi.restoreAllMocks();
});

describe("the children of an item", () => {
  it("lists them in the order of the tree", async () => {
    seed();
    await openPanel("e1");
    await expect.poll(children).toEqual(["KEEL-3", "KEEL-4", "KEEL-5"]);
  });

  it("opens a child in the panel on click", async () => {
    seed();
    await openPanel("e1");
    await page.getByRole("button", { name: "Task KEEL-4 Second task", exact: true }).click();
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Second task");
  });

  it("shows the header and its add action alone for an item without children", async () => {
    const core = seed();
    await openPanel("t2");
    const section = () => document.querySelector("[data-slot=item-detail-hierarchy]") as HTMLElement;
    await expect.poll(() => core.queriesOf("list_children").length).toBeGreaterThan(0);
    await expect.element(page.getByRole("button", { name: "Add child" })).toBeVisible();
    await expect.poll(() => section().querySelector("[role=status]")).toBeNull();
    await expect.poll(() => section().textContent).toBe("Sub-items");
    expect(section().querySelector("[data-slot=panel-section]")!.children).toHaveLength(1);
    expect(section().getBoundingClientRect().height).toBe(28);
  });

  it("shows a loading state while the children are read", async () => {
    const core = seed();
    let release: () => void = () => {};
    core.state.gates.set("list_children", new Promise<void>((resolve) => (release = resolve)));
    await openPanel("e1");
    await expect.element(page.getByRole("status", { name: "Loading child items" })).toBeInTheDocument();
    release();
    await expect.poll(children).toEqual(["KEEL-3", "KEEL-4", "KEEL-5"]);
  });

  it("shows why the children could not be read, and reads them again on retry", async () => {
    const core = seed();
    core.state.failNextQuery.set("list_children", { kind: "storage", message: "The index is gone." });
    await openPanel("e1");
    await expect.element(page.getByText("The index is gone.", { exact: true })).toBeInTheDocument();
    await page.getByRole("button", { name: "Try again" }).click();
    await expect.poll(children).toEqual(["KEEL-3", "KEEL-4", "KEEL-5"]);
  });
});

describe("the sub-items section", () => {
  const rect = (element: Element) => element.getBoundingClientRect();
  const section = () => document.querySelector("[data-slot=item-detail-hierarchy]") as HTMLElement;

  it("says how many sub-items are done, also when none is", async () => {
    const core = seed();
    core.state.workflows[0]!.statuses.push({
      id: "s-done",
      name: "Done",
      category: "done",
      color: "#22c55e",
      rank: "9",
      tombstone: null,
    });
    await openPanel("e1");
    await expect.poll(children).toEqual(["KEEL-3", "KEEL-4", "KEEL-5"]);
    const count = () => section().querySelector("[data-slot=panel-section-header] [data-slot=count]")?.textContent;
    await expect.poll(count).toBe("0 of 3 done");
    core.state.items.find((item) => item.id === "t2")!.status = "s-done";
    await core.emitChange([{ type: "item", id: "t2" }]);
    await expect.poll(count).toBe("1 of 3 done");
  });

  it("counts nothing as done before the workflow is read", async () => {
    const core = seed();
    core.state.gates.set("list_workflows", new Promise<void>(() => {}));
    await renderWithCore(
      <ChildrenSection
        detail={{ node: core.state.items.find((item) => item.id === "e1")!, project: "p1" } as ItemDetail_Serialize}
        onOpenItem={() => {}}
      />,
    );
    await expect.element(page.getByRole("button", { name: /^Task KEEL-4/ })).toBeInTheDocument();
    expect(document.querySelector("[data-slot=count]")).toBeNull();
  });

  it("starts with a 28 px header: the name in weight 600, the count and the add action", async () => {
    seed();
    await openPanel("e1");
    await expect.poll(children).toEqual(["KEEL-3", "KEEL-4", "KEEL-5"]);
    const heading = page.getByRole("heading", { name: "Sub-items" });
    const header = heading.element().closest("[data-slot=panel-section-header]") as HTMLElement;
    expect(rect(header).height).toBe(28);
    await expect.element(heading).toBeVisible();
    expect(getComputedStyle(heading.element()).fontWeight).toBe("600");
    expect(getComputedStyle(heading.element()).fontSize).toBe("13px");
    await expect.poll(() => header.querySelector("[data-slot=count]")?.textContent).toBe("0 of 3 done");
    const add = page.getByRole("button", { name: "Add child" });
    expect(rect(add.element()).height).toBe(28);
    await add.hover();
    await expect.element(page.getByText("Add child", { exact: true }).last()).toBeVisible();
  });

  it("shows each child as a 32 px row with its status mark, key, kind icon, title and assignees", async () => {
    const core = seed();
    core.state.items.find((item) => item.id === "t2")!.assignees = [PERSON];
    await openPanel("e1");
    await expect.poll(children).toEqual(["KEEL-3", "KEEL-4", "KEEL-5"]);
    const second = section().querySelectorAll("ul li")[1] as HTMLElement;
    expect(rect(second).height).toBe(32);
    expect(second.querySelector("[data-slot=status-mark]")?.getAttribute("aria-label")).toBe("To do");
    expect(second.querySelector("[data-slot=item-key]")?.textContent).toBe("KEEL-4");
    expect(second.querySelector("[data-slot=kind-icon]")?.getAttribute("data-kind")).toBe("task");
    expect(second.textContent).toContain("Second task");
    expect(second.querySelector("[data-slot=avatar-mark]")?.getAttribute("aria-label")).toBe("Me");
    expect(second.querySelector("[data-slot=badge]")).toBeNull();
    const first = section().querySelectorAll("ul li")[0] as HTMLElement;
    expect(first.querySelector("[data-slot=avatar-empty]")).not.toBeNull();
    expect(rect(first).bottom).toBe(rect(second).top);
  });

  it("names the move buttons in a tooltip and shows them on hover", async () => {
    seed();
    await openPanel("e1");
    await expect.poll(children).toEqual(["KEEL-3", "KEEL-4", "KEEL-5"]);
    const move = page.getByRole("button", { name: "Move KEEL-4 down" });
    expect(getComputedStyle(move.element().parentElement!).opacity).toBe("0");
    await page.getByRole("button", { name: "Task KEEL-4 Second task" }).hover();
    await expect.poll(() => getComputedStyle(move.element().parentElement!).opacity).toBe("1");
    await move.hover();
    await expect.element(page.getByText("Move down", { exact: true })).toBeVisible();
  });

});

describe("moving a child", () => {
  it("moves the second child up to the first place", async () => {
    const core = seed();
    await openPanel("e1");
    await expect.poll(children).toEqual(["KEEL-3", "KEEL-4", "KEEL-5"]);
    await page.getByRole("button", { name: "Move KEEL-4 up" }).click();
    expect(core.commandsOf("move_item")).toEqual([
      { type: "move_item", id: "t2", new_parent: "e1", place: { type: "first" } },
    ]);
    await expect.poll(children).toEqual(["KEEL-4", "KEEL-3", "KEEL-5"]);
  });

  it("moves the third child up to after the first", async () => {
    const core = seed();
    await openPanel("e1");
    await expect.poll(children).toEqual(["KEEL-3", "KEEL-4", "KEEL-5"]);
    await page.getByRole("button", { name: "Move KEEL-5 up" }).click();
    expect(core.commandsOf("move_item")).toEqual([
      { type: "move_item", id: "t3", new_parent: "e1", place: { type: "after", value: "t1" } },
    ]);
    await expect.poll(children).toEqual(["KEEL-3", "KEEL-5", "KEEL-4"]);
  });

  it("moves a child down to after the next one", async () => {
    const core = seed();
    await openPanel("e1");
    await expect.poll(children).toEqual(["KEEL-3", "KEEL-4", "KEEL-5"]);
    await page.getByRole("button", { name: "Move KEEL-3 down" }).click();
    expect(core.commandsOf("move_item")).toEqual([
      { type: "move_item", id: "t1", new_parent: "e1", place: { type: "after", value: "t2" } },
    ]);
    await expect.poll(children).toEqual(["KEEL-4", "KEEL-3", "KEEL-5"]);
  });

  it("cannot move the first child up or the last one down", async () => {
    seed();
    await openPanel("e1");
    await expect.poll(children).toEqual(["KEEL-3", "KEEL-4", "KEEL-5"]);
    await expect.element(page.getByRole("button", { name: "Move KEEL-3 up" })).toBeDisabled();
    await expect.element(page.getByRole("button", { name: "Move KEEL-5 down" })).toBeDisabled();
    await expect.element(page.getByRole("button", { name: "Move KEEL-3 down" })).toBeEnabled();
  });

  it("shows the core's refusal of a move and keeps the order", async () => {
    const core = seed();
    core.state.refuseNext.set("move_item", REFUSALS.ownSubtree);
    await openPanel("e1");
    await expect.poll(children).toEqual(["KEEL-3", "KEEL-4", "KEEL-5"]);
    await page.getByRole("button", { name: "Move KEEL-4 up" }).click();
    await expect.element(page.getByRole("alert")).toHaveTextContent(REFUSALS.ownSubtree.message);
    expect(children()).toEqual(["KEEL-3", "KEEL-4", "KEEL-5"]);
  });
});

describe("adding a child", () => {
  const dialog = () => page.getByRole("dialog");

  it("creates a task under an epic", async () => {
    const core = seed();
    await openPanel("e1");
    await expect.poll(children).toEqual(["KEEL-3", "KEEL-4", "KEEL-5"]);
    await page.getByRole("button", { name: "Add child" }).click();
    await expect.element(dialog().getByRole("combobox", { name: /^Kind: / })).toHaveTextContent("Task");
    await expect
      .element(dialog().getByRole("combobox", { name: /^Parent: / }))
      .toHaveTextContent("KEEL-1 Docs epic");
    await dialog().getByRole("textbox", { name: "Title", exact: true }).fill("A new task");
    await dialog().getByRole("button", { name: "Create item" }).click();
    await expect.poll(() => core.commandsOf("create_item").length).toBe(1);
    expect(core.commandsOf("create_item")[0]).toMatchObject({
      type: "create_item",
      kind: "task",
      parent: "e1",
      title: "A new task",
    });
    await expect.poll(() => children().length).toBe(4);
  });

  it("creates a subtask under a task", async () => {
    const core = seed();
    await openPanel("t2");
    await page.getByRole("button", { name: "Add child" }).click();
    await expect.element(dialog().getByRole("combobox", { name: /^Kind: / })).toHaveTextContent("Subtask");
    await dialog().getByRole("textbox", { name: "Title", exact: true }).fill("A new subtask");
    await dialog().getByRole("button", { name: "Create item" }).click();
    await expect.poll(() => core.commandsOf("create_item").length).toBe(1);
    expect(core.commandsOf("create_item")[0]).toMatchObject({
      type: "create_item",
      kind: "subtask",
      parent: "t2",
    });
    await expect.poll(children).toHaveLength(1);
  });

  it("offers no child to a subtask", async () => {
    seed();
    await openPanel("s1");
    await expect.element(page.getByRole("heading", { name: "Sub-items" })).toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Add child" })).not.toBeInTheDocument();
  });

  it("asks for the required custom fields of the project before it creates the child", async () => {
    const core = seed();
    core.state.fields.push({ ...field("f1", "Component", "text"), required: true });
    await openPanel("e1");
    await page.getByRole("button", { name: "Add child" }).click();
    await dialog().getByRole("textbox", { name: "Title", exact: true }).fill("Needs a component");
    await dialog().getByRole("button", { name: "Create item" }).click();
    await expect.element(dialog().getByText("Component is required.")).toBeInTheDocument();
    expect(core.commandsOf("create_item")).toEqual([]);
  });
});

describe("the sub-items section in a read-only workspace", () => {
  it("disables the add and move buttons, keeps the rows readable and sends nothing", async () => {
    const core = seed();
    await openPanel("e1", () => {}, { readOnly: true });
    await expect.poll(children).toEqual(["KEEL-3", "KEEL-4", "KEEL-5"]);
    await expect.element(page.getByRole("button", { name: "Add child" })).toBeDisabled();
    for (const name of ["Move KEEL-4 up", "Move KEEL-4 down", "Move KEEL-5 up", "Move KEEL-3 down"]) {
      await expect.element(page.getByRole("button", { name })).toBeDisabled();
    }
    await expect.element(page.getByRole("button", { name: "Task KEEL-4 Second task" })).toBeEnabled();
    expect(core.commandsOf("move_item")).toEqual([]);
    expect(core.commandsOf("create_item")).toEqual([]);
  });

  it("keeps them enabled in a writable workspace", async () => {
    seed();
    await openPanel("e1");
    await expect.poll(children).toEqual(["KEEL-3", "KEEL-4", "KEEL-5"]);
    await expect.element(page.getByRole("button", { name: "Add child" })).toBeEnabled();
    await expect.element(page.getByRole("button", { name: "Move KEEL-4 up" })).toBeEnabled();
    await expect.element(page.getByRole("button", { name: "Move KEEL-4 down" })).toBeEnabled();
  });
});
