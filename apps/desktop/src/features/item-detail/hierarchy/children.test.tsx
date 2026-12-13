// The drawer, the create dialog and the parent list are placed by the stylesheet.
import "@/styles/globals.css";
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { installMatchMedia } from "@/test/match-media";
import { field } from "@/test/mock-core";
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

  it("shows the empty state for an item without children", async () => {
    seed();
    await openPanel("t2");
    await expect.element(page.getByText("No child items", { exact: true })).toBeInTheDocument();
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
    await expect.element(dialog().getByRole("combobox", { name: "Kind", exact: true })).toHaveTextContent("Task");
    await expect
      .element(dialog().getByRole("combobox", { name: "Parent", exact: true }))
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
    await expect.element(dialog().getByRole("combobox", { name: "Kind", exact: true })).toHaveTextContent("Subtask");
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
    await expect.element(page.getByText("No child items", { exact: true })).toBeInTheDocument();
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
