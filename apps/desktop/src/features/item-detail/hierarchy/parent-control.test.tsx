// The panel is a drawer, the menus and the picker are popups: all are placed by the stylesheet.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { installMatchMedia } from "@/test/match-media";
import { openPanel, REFUSALS, seed } from "./test-harness";

/** The labels of the crumbs of the path in the panel's header bar, in order. */
const crumbs = () =>
  [...document.querySelectorAll("[data-slot=item-panel-bar] nav li")].map((crumb) => crumb.textContent);

const chevron = () => page.getByRole("button", { name: "Parent options", exact: true });
const actions = () => page.getByRole("button", { name: "Item actions", exact: true });
const picker = () => page.getByRole("combobox", { name: "Parent", exact: true });
const item = (name: string | RegExp) => page.getByRole("menuitem", { name });

/** Lets the work that waits for the next frames run. */
async function afterFrames() {
  for (let frame = 0; frame < 3; frame += 1) await new Promise(requestAnimationFrame);
}

async function choose(option: string) {
  await picker().click();
  await page.getByRole("option", { name: option, exact: true }).click();
}

async function changeParent(option: string) {
  await chevron().click();
  await item("Change parent…").click();
  await choose(option);
}

beforeEach(async () => {
  installMatchMedia(false);
  await page.viewport(1024, 768);
});

afterEach(async () => {
  await cleanup();
  clearMocks();
  vi.restoreAllMocks();
  await page.viewport(414, 896);
});

describe("the parent in the breadcrumb", () => {
  it("has no Parent section and no picker in the content of the panel", async () => {
    seed();
    await openPanel("t1");
    await expect.element(page.getByRole("heading", { name: "Sub-items" })).toBeInTheDocument();
    await expect.element(page.getByRole("heading", { name: "Parent", exact: true })).not.toBeInTheDocument();
    await expect.element(picker()).not.toBeInTheDocument();
  });

  it("has the chevron next to the crumb of the direct parent only", async () => {
    seed();
    await openPanel("s1");
    await expect.element(chevron()).toBeInTheDocument();
    expect(chevron().element().closest("li")?.textContent).toBe("Write the docs");
  });

  it("opens the picker from the chevron and moves the item to the end of the chosen parent", async () => {
    const core = seed();
    await openPanel("t1");
    await changeParent("KEEL-2 Other epic");
    expect(core.commandsOf("move_item")).toEqual([
      { type: "move_item", id: "t1", new_parent: "e2", place: { type: "last" } },
    ]);
    await expect.poll(crumbs).toEqual(["Keel", "Other epic"]);
    await expect.element(picker()).not.toBeInTheDocument();
  });

  it("offers the same picker as Move to… in the item actions, and gives them the focus back", async () => {
    const core = seed();
    await openPanel("t1");
    await actions().click();
    await item("Move to…").click();
    await expect.element(picker()).toHaveValue("KEEL-1 Docs epic");
    await expect.element(picker()).toHaveFocus();
    await choose("KEEL Keel");
    expect(core.commandsOf("move_item")).toEqual([
      { type: "move_item", id: "t1", new_parent: "p1", place: { type: "last" } },
    ]);
    await expect.poll(crumbs).toEqual(["Keel"]);
    await expect.element(actions()).toHaveFocus();
  });

  it("moves the item with the keyboard alone", async () => {
    const core = seed();
    await openPanel("t1");
    await expect.element(chevron()).toBeInTheDocument();
    (chevron().element() as HTMLElement).focus();
    await userEvent.keyboard("{Enter}");
    await expect.element(item("Change parent…")).toHaveFocus();
    await userEvent.keyboard("{Enter}");
    await expect.element(picker()).toHaveFocus();
    await userEvent.keyboard("{ArrowDown}");
    await expect.element(page.getByRole("option", { name: "KEEL-2 Other epic" })).toBeInTheDocument();
    await userEvent.keyboard("{ArrowDown}");
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => core.commandsOf("move_item")).toEqual([
      { type: "move_item", id: "t1", new_parent: "e2", place: { type: "last" } },
    ]);
  });

  for (const [entry, choice, path] of [
    ["Move to the top of Keel", null, ["Keel"]],
    ["Change parent…", "KEEL-2 Other epic", ["Keel", "Other epic"]],
  ] as const) {
    it(`leaves the focus on the new parent's chevron after ${entry} by keyboard`, async () => {
      seed();
      await openPanel("t1");
      await expect.element(chevron()).toBeInTheDocument();
      (chevron().element() as HTMLElement).focus();
      await userEvent.keyboard("{Enter}");
      await expect.element(item("Change parent…")).toHaveFocus();
      if (choice === null) {
        await userEvent.keyboard("{ArrowDown}");
        await expect.element(item(entry)).toHaveFocus();
        await userEvent.keyboard("{Enter}");
      } else {
        await userEvent.keyboard("{Enter}");
        await expect.element(picker()).toHaveFocus();
        await userEvent.keyboard("{ArrowDown}");
        await expect.element(page.getByRole("option", { name: choice })).toBeInTheDocument();
        await userEvent.keyboard("{ArrowDown}");
        await userEvent.keyboard("{Enter}");
      }
      await expect.poll(crumbs).toEqual(path);
      await expect.element(chevron()).toHaveFocus();
      // Nothing that is still closing takes it away again.
      await expect.element(page.getByRole("menu")).not.toBeInTheDocument();
      await expect.element(picker()).not.toBeInTheDocument();
      await afterFrames();
      await expect.element(chevron()).toHaveFocus();
      expect(chevron().element().matches(":focus-visible")).toBe(true);
    });
  }

  it("puts the focus on the new chevron when the old one had it back before the core answered", async () => {
    const core = seed();
    let release: () => void = () => {};
    core.state.commandGates.set("move_item", new Promise<void>((resolve) => (release = resolve)));
    await openPanel("t1");
    await chevron().click();
    await item("Move to the top of Keel").click();
    await expect.element(page.getByRole("menu")).not.toBeInTheDocument();
    await expect.element(chevron()).toHaveFocus();
    release();
    await expect.poll(crumbs).toEqual(["Keel"]);
    await expect.element(chevron()).toHaveFocus();
    await afterFrames();
    await expect.element(chevron()).toHaveFocus();
  });

  it("puts the focus on the new chevron when the item goes back under a parent it had", async () => {
    const core = seed();
    await openPanel("t1");
    await changeParent("KEEL-2 Other epic");
    await expect.poll(crumbs).toEqual(["Keel", "Other epic"]);
    await expect.element(chevron()).toHaveFocus();
    // The path under the first parent is still cached, so its chevron is drawn at once.
    let release: () => void = () => {};
    core.state.commandGates.set("move_item", new Promise<void>((resolve) => (release = resolve)));
    await changeParent("KEEL-1 Docs epic");
    await expect.element(picker()).not.toBeInTheDocument();
    await expect.element(chevron()).toHaveFocus();
    release();
    await expect.poll(crumbs).toEqual(["Keel", "Docs epic"]);
    await afterFrames();
    await expect.element(chevron()).toHaveFocus();
  });

  it("does not take the focus back when it was moved elsewhere during the move", async () => {
    const core = seed();
    let release: () => void = () => {};
    core.state.commandGates.set("move_item", new Promise<void>((resolve) => (release = resolve)));
    await openPanel("t1");
    await chevron().click();
    await item("Move to the top of Keel").click();
    await expect.element(page.getByRole("menu")).not.toBeInTheDocument();
    const title = page.getByRole("textbox", { name: "Title" });
    await title.click();
    release();
    await expect.poll(crumbs).toEqual(["Keel"]);
    await expect.element(chevron()).toBeInTheDocument();
    await afterFrames();
    await expect.element(title).toHaveFocus();
  });

  it("closes the list of the picker on Escape, then the picker, and leaves the panel open", async () => {
    const core = seed();
    await openPanel("t1");
    await chevron().click();
    await item("Change parent…").click();
    await expect.element(picker()).toHaveFocus();
    await userEvent.keyboard("{ArrowDown}");
    await expect.element(page.getByRole("option", { name: "KEEL-2 Other epic" })).toBeInTheDocument();
    await userEvent.keyboard("{Escape}");
    await expect.element(page.getByRole("option", { name: "KEEL-2 Other epic" })).not.toBeInTheDocument();
    await expect.element(picker()).toBeInTheDocument();
    await userEvent.keyboard("{Escape}");
    await expect.element(picker()).not.toBeInTheDocument();
    await expect.element(page.getByRole("textbox", { name: "Title" })).toBeInTheDocument();
    await expect.element(chevron()).toHaveFocus();
    expect(core.commandsOf("move_item")).toEqual([]);
  });

  it("sends nothing when the parent it already has is chosen", async () => {
    const core = seed();
    await openPanel("t1");
    await changeParent("KEEL-1 Docs epic");
    expect(core.commandsOf("move_item")).toEqual([]);
  });

  it("moves an item that is under another item to the top of the project", async () => {
    const core = seed();
    await openPanel("t1");
    await chevron().click();
    await item("Move to the top of Keel").click();
    expect(core.commandsOf("move_item")).toEqual([
      { type: "move_item", id: "t1", new_parent: "p1", place: { type: "last" } },
    ]);
    await expect.poll(crumbs).toEqual(["Keel"]);
  });

  it("does not offer the top of the project to an item that is directly under it", async () => {
    seed();
    await openPanel("e1");
    await chevron().click();
    await expect.element(item("Change parent…")).toBeInTheDocument();
    await expect.element(item(/Move to the top/)).not.toBeInTheDocument();
  });

  it("lists the top of the project disabled for a subtask, with the reason", async () => {
    seed();
    await openPanel("s1");
    await chevron().click();
    const top = item(/Move to the top of Keel/);
    await expect.element(top).toHaveAttribute("aria-disabled", "true");
    expect(top.element().textContent).toContain("A subtask goes under a task.");
    await expect.element(item("Change parent…")).not.toHaveAttribute("aria-disabled", "true");
  });

  for (const [name, refusal] of Object.entries(REFUSALS)) {
    it(`shows the refusal ${name} at the breadcrumb and keeps the real path`, async () => {
      const core = seed();
      core.state.refuseNext.set("move_item", refusal);
      await openPanel("t1");
      await changeParent("KEEL-2 Other epic");
      const alert = page.getByRole("alert");
      await expect.element(alert).toHaveTextContent(refusal.message);
      const bar = document.querySelector("[data-slot=item-panel-bar]");
      expect(bar?.nextElementSibling).toBe(alert.element());
      await expect.poll(crumbs).toEqual(["Keel", "Docs epic"]);
      expect(core.state.parents.get("t1")).toBe("e1");
    });
  }

  it("shows the refusal of a move to the top, and clears it with the next move", async () => {
    const core = seed();
    core.state.refuseNext.set("move_item", REFUSALS.parentKind);
    await openPanel("t1");
    await chevron().click();
    await item("Move to the top of Keel").click();
    await expect.element(page.getByRole("alert")).toHaveTextContent(REFUSALS.parentKind.message);
    await expect.poll(crumbs).toEqual(["Keel", "Docs epic"]);
    await changeParent("KEEL-2 Other epic");
    await expect.poll(crumbs).toEqual(["Keel", "Other epic"]);
    await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
    expect(core.commandsOf("move_item")).toHaveLength(2);
  });

  it("disables the moving entries while a move runs", async () => {
    const core = seed();
    let release: () => void = () => {};
    core.state.commandGates.set("move_item", new Promise<void>((resolve) => (release = resolve)));
    await openPanel("t1");
    await chevron().click();
    await item("Move to the top of Keel").click();
    await chevron().click();
    await expect.element(item("Change parent…")).toHaveAttribute("aria-disabled", "true");
    await expect.element(item("Move to the top of Keel")).toHaveAttribute("aria-disabled", "true");
    release();
    await expect.poll(crumbs).toEqual(["Keel"]);
    expect(core.commandsOf("move_item")).toHaveLength(1);
  });
});

describe("the breadcrumb in a read-only workspace", () => {
  it("disables the moving entries of the crumb's menu and of the item actions", async () => {
    const core = seed();
    await openPanel("t1", () => {}, { readOnly: true });
    await chevron().click();
    await expect.element(item("Change parent…")).toHaveAttribute("aria-disabled", "true");
    await expect.element(item("Move to the top of Keel")).toHaveAttribute("aria-disabled", "true");
    await userEvent.keyboard("{Escape}");
    await actions().click();
    await expect.element(item("Move to…")).toHaveAttribute("aria-disabled", "true");
    expect(core.commandsOf("move_item")).toEqual([]);
  });

  it("still opens what the crumbs name", async () => {
    seed();
    const onOpenProject = vi.fn();
    await openPanel("t1", onOpenProject, { readOnly: true });
    const path = page.getByRole("navigation", { name: "Item path" });
    await path.getByRole("button", { name: "Keel", exact: true }).click();
    expect(onOpenProject).toHaveBeenCalledExactlyOnceWith("p1");
    await path.getByRole("button", { name: "Docs epic", exact: true }).click();
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Docs epic");
  });

  it("enables the moving entries in a writable workspace", async () => {
    seed();
    await openPanel("t1");
    await chevron().click();
    await expect.element(item("Change parent…")).not.toHaveAttribute("aria-disabled", "true");
    await expect.element(item("Move to the top of Keel")).not.toHaveAttribute("aria-disabled", "true");
  });
});
