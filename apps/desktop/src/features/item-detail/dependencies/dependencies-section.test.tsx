// The panel, the combobox and the toasts are placed by the stylesheet.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { toastManager } from "@/components/ui/toast";
import { renderApp } from "@/features/shell/render-app";
import type { ItemDetail_Serialize } from "@/lib/bindings.gen";
import { installMatchMedia } from "@/test/match-media";
import { node } from "@/test/mock-core";
import { dependenciesSlot } from "./dependencies-section";
import { dependency, type Shell, seed } from "./test-seed";

beforeEach(() => {
  installMatchMedia(false);
  window.localStorage.clear();
});

afterEach(async () => {
  toastManager.close();
  await cleanup();
  clearMocks();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  window.localStorage.clear();
});

const section = () => document.querySelector("[data-slot=item-detail-dependencies]") as HTMLElement;
const group = (side: "depends_on" | "blocks") =>
  section().querySelector(`[data-slot=dependency-group][data-side=${side}]`) as HTMLElement | null;
/** The keys of the rows of a group, in order. */
const keys = (side: "depends_on" | "blocks") =>
  [...(group(side)?.querySelectorAll("[data-slot=dependency] [data-slot=item-key]") ?? [])].map(
    (key) => key.textContent,
  );
const addAction = () => page.getByRole("button", { name: "Add dependency", exact: true });
const picker = () => page.getByRole("combobox", { name: /Item this one/ });

/** Waits for the dependencies to have been read and none to be drawn: the header and its add action alone. */
async function noDependencies() {
  await expect.element(addAction()).toBeEnabled();
  await expect.poll(() => section().textContent).toBe("Dependencies");
  expect(section().querySelector("[data-slot=panel-section]")!.children).toHaveLength(1);
}

/** Opens the panel of an item over the list of its project, and waits for its dependencies. */
async function open(itemId: string) {
  const rendered = await renderApp(`/projects/p1/list?item=${itemId}`);
  await expect.element(page.getByRole("heading", { name: "Dependencies" })).toBeInTheDocument();
  return rendered;
}

/** Waits for the section to have drawn its rows. */
const rowsDrawn = () => expect.poll(() => section().querySelectorAll("[data-slot=dependency]").length);

/** Fails when a toast is on the page at any moment of the next 300 ms (the banner of a read-only workspace is not one). */
async function expectNoToast() {
  const until = Date.now() + 300;
  do {
    expect(document.querySelector("[data-slot=toast-title]")?.textContent ?? null).toBeNull();
    await new Promise((resolve) => setTimeout(resolve, 25));
  } while (Date.now() < until);
}

const commandsOf = (shell: Shell, type: string) =>
  shell
    .callsOf(`core_execute:${type}`)
    .map((call) => (call.payload as { command: unknown }).command);

describe("the groups", () => {
  it("shows what the item depends on and what it blocks, each with status mark, key and title", async () => {
    seed();
    await open("t1");
    await expect.poll(() => keys("depends_on")).toEqual(["KEEL-2"]);
    expect(keys("blocks")).toEqual(["KEEL-3"]);
    const dependsOn = group("depends_on") as HTMLElement;
    expect(dependsOn.querySelector("h4")?.textContent).toContain("Depends on");
    expect(dependsOn.querySelector("[data-slot=status-mark]")?.getAttribute("aria-label")).toBe("Done");
    expect(dependsOn.textContent).toContain("Design the layout");
    const blocks = group("blocks") as HTMLElement;
    expect(blocks.querySelector("h4")?.textContent).toContain("Blocks");
    expect(blocks.querySelector("[data-slot=status-mark]")?.getAttribute("aria-label")).toBe("To do");
    expect(blocks.textContent).toContain("Review the docs");
  });

  it("puts a dependency on the other side in the panel of its other end", async () => {
    seed();
    await open("t3");
    await expect.poll(() => keys("depends_on")).toEqual(["KEEL-1"]);
    expect(group("blocks")).toBeNull();
  });

  it("starts with a 28 px header: the name in weight 600 and a 28 px add action", async () => {
    seed();
    await open("t1");
    await rowsDrawn().toBe(2);
    const heading = page.getByRole("heading", { name: "Dependencies" });
    const header = heading.element().closest("[data-slot=panel-section-header]") as HTMLElement;
    expect(header.getBoundingClientRect().height).toBe(28);
    expect(getComputedStyle(heading.element()).fontWeight).toBe("600");
    expect(addAction().element().getBoundingClientRect().height).toBe(28);
    await addAction().hover();
    await expect.element(page.getByText("Add dependency", { exact: true }).last()).toBeVisible();
  });

  it("marks only the violated dependency, in --destructive, with the reason in a tooltip", async () => {
    seed();
    await open("t1");
    await rowsDrawn().toBe(2);
    expect(group("depends_on")?.querySelector("[data-slot=dependency-violated]")).toBeNull();
    const mark = group("blocks")?.querySelector("[data-slot=dependency-violated]") as SVGElement;
    expect(mark).not.toBeNull();
    expect(mark.classList.contains("text-destructive")).toBe(true);
    const row = page.getByRole("button", { name: /^Blocks KEEL-3/ });
    await expect.element(row).toHaveAccessibleName("Blocks KEEL-3 Review the docs, KEEL-3 starts before KEEL-1 is due");
    await row.hover();
    await expect.element(page.getByText("KEEL-3 starts before KEEL-1 is due", { exact: true }).last()).toBeVisible();
  });

  it("names the predecessor of a violated dependency on the successor's panel", async () => {
    seed();
    await open("t3");
    await rowsDrawn().toBe(1);
    await expect
      .element(page.getByRole("button", { name: /^Depends on KEEL-1/ }))
      .toHaveAccessibleName("Depends on KEEL-1 Write the docs, KEEL-3 starts before KEEL-1 is due");
  });

  it("reads the state of the dependency from the core after the dates change", async () => {
    const shell = seed();
    await open("t1");
    await rowsDrawn().toBe(2);
    expect(group("blocks")?.querySelector("[data-slot=dependency-violated]")).not.toBeNull();
    const t3 = shell.state.items.find((item) => item.id === "t3");
    if (t3) t3.start_date = "2026-06-21";
    await shell.emitChange([{ type: "item", id: "t3" }]);
    await expect.poll(() => group("blocks")?.querySelector("[data-slot=dependency-violated]")).toBeNull();
  });

  it("shows no section for a project", () => {
    const project = node("p1", "project", "KEEL", "Keel");
    const slot = dependenciesSlot({ onOpenItem: () => {} });
    expect(slot({ node: project, project: "p1" } as unknown as ItemDetail_Serialize)).toBeNull();
    expect(slot({ node: node("t1", "task", "KEEL-1", "A"), project: "p1" } as unknown as ItemDetail_Serialize)).not.toBeNull();
  });

  it("opens the item of a row in the panel", async () => {
    seed();
    const { router } = await open("t1");
    await rowsDrawn().toBe(2);
    await page.getByRole("button", { name: /^Depends on KEEL-2/ }).click();
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Design the layout");
    expect(router.state.location.search).toMatchObject({ item: "t2" });
    await expect.poll(() => keys("blocks")).toEqual(["KEEL-1"]);
  });

  it("shows a row whose item the core could not read as unavailable, and removes it by its IDs", async () => {
    const shell = seed();
    type Invoke = (command: string, args: unknown, options: unknown) => Promise<unknown>;
    const internals = (window as unknown as { __TAURI_INTERNALS__: { invoke: Invoke } }).__TAURI_INTERNALS__;
    const invoke = internals.invoke;
    internals.invoke = async (command, args, options) => {
      const answer = await invoke(command, args, options);
      const asked = command === "core_query" ? (args as { query: { type: string } }).query.type : null;
      if (asked === "list_dependencies") {
        for (const row of (answer as { value: { dependencies: { predecessor: unknown }[] } }).value.dependencies) {
          row.predecessor = null;
        }
      }
      return answer;
    };
    await open("t1");
    await rowsDrawn().toBe(2);
    const unavailable = section().querySelector("[data-slot=dependency-unavailable]");
    expect(unavailable?.textContent).toBe("Item not available");
    await page.getByRole("button", { name: "Remove unavailable item from Depends on" }).click();
    await expect.poll(() => commandsOf(shell, "remove_dependency")).toEqual([
      { type: "remove_dependency", from: "t2", to: "t1" },
    ]);
  });

  it("shows the item that was deleted as not found, with no section", async () => {
    const shell = seed();
    await open("t1");
    await rowsDrawn().toBe(2);
    const item = shell.state.items.find((candidate) => candidate.id === "t1");
    if (item) item.tombstone = { deleted_at: 1, deleted_by: "u" };
    await shell.emitChange([{ type: "item", id: "t1" }]);
    await expect.element(page.getByText("Item not found", { exact: true })).toBeInTheDocument();
    expect(document.querySelector("[data-slot=item-detail-dependencies]")).toBeNull();
  });

  it("draws a dependency the core reports as changed by someone else", async () => {
    const shell = seed();
    await open("t4");
    await noDependencies();
    shell.state.dependencies.push(dependency("d9", "t5", "t4"));
    await shell.emitChange([{ type: "dependency", id: "d9" }]);
    await expect.poll(() => keys("depends_on")).toEqual(["KEEL-5"]);
  });
});

describe("the states", () => {
  it("is its header and the add action alone for an item without dependencies", async () => {
    seed();
    await open("t4");
    await noDependencies();
  });

  it("shows a skeleton in the shape of the rows while they are read", async () => {
    const shell = seed();
    let release: () => void = () => {};
    shell.state.gates.set("core_query:list_dependencies", new Promise<void>((resolve) => (release = resolve)));
    await renderApp("/projects/p1/list?item=t1");
    await expect.element(page.getByRole("status", { name: "Loading dependencies" })).toBeInTheDocument();
    expect(section().querySelectorAll("[data-slot=skeleton]").length).toBeGreaterThan(0);
    await expect.element(addAction()).toBeDisabled();
    release();
    await rowsDrawn().toBe(2);
    expect(document.querySelector("[role=status][aria-label='Loading dependencies']")).toBeNull();
  });

  it("shows why the dependencies could not be read, never as an empty state, and reads them again on retry", async () => {
    const shell = seed();
    shell.state.failNext.set("core_query:list_dependencies", () => {
      throw { kind: "storage", message: "The document is busy." };
    });
    await renderApp("/projects/p1/list?item=t1");
    await expect.element(page.getByText("The dependencies could not be loaded", { exact: false })).toBeInTheDocument();
    await expect.element(page.getByText("The document is busy.", { exact: true })).toBeInTheDocument();
    await page.getByRole("button", { name: "Try again" }).click();
    await rowsDrawn().toBe(2);
  });
});

describe("adding a dependency", () => {
  it("lists the live items of the project but not the item itself, found by key or title", async () => {
    seed();
    await open("t1");
    await rowsDrawn().toBe(2);
    await addAction().click();
    await expect.element(picker()).toHaveFocus();
    await userEvent.keyboard("{ArrowDown}");
    const options = () => [...document.querySelectorAll("[role=option]")].map((option) => option.textContent);
    await expect.poll(options).toEqual([
      "KEEL-2Design the layout",
      "KEEL-3Review the docs",
      "KEEL-4Collect the screenshots",
      "KEEL-5Translate the docs",
    ]);
    await userEvent.keyboard("screenshots");
    await expect.poll(options).toEqual(["KEEL-4Collect the screenshots"]);
    await userEvent.keyboard("{Control>}a{/Control}KEEL-5");
    await expect.poll(options).toEqual(["KEEL-5Translate the docs"]);
    await userEvent.keyboard("{Control>}a{/Control}nothing like it");
    await expect.element(page.getByText("No items found.", { exact: true })).toBeInTheDocument();
  });

  it("leaves a deleted item and an item of another project out", async () => {
    const shell = seed();
    const t5 = shell.state.items.find((item) => item.id === "t5");
    if (t5) t5.tombstone = { deleted_at: 1, deleted_by: "u" };
    await open("t1");
    await rowsDrawn().toBe(2);
    await addAction().click();
    await userEvent.keyboard("{ArrowDown}");
    await expect.element(page.getByRole("option", { name: /KEEL-4/ })).toBeInTheDocument();
    expect(document.body.textContent).not.toContain("Translate the docs");
    expect(document.body.textContent).not.toContain("Website copy");
  });

  it("adds a dependency on the chosen item, as the item that has to finish first, and draws it", async () => {
    const shell = seed();
    await open("t1");
    await rowsDrawn().toBe(2);
    await addAction().click();
    await userEvent.keyboard("{ArrowDown}");
    await page.getByRole("option", { name: /KEEL-4/ }).click();
    await expect.poll(() => commandsOf(shell, "add_dependency")).toEqual([
      { type: "add_dependency", from: "t4", to: "t1" },
    ]);
    await expect.poll(() => keys("depends_on")).toEqual(["KEEL-2", "KEEL-4"]);
    expect(keys("blocks")).toEqual(["KEEL-3"]);
    // The picker is closed, and the focus is on the add action again.
    expect(document.querySelector("[data-slot=dependency-picker]")).toBeNull();
    await expect.element(addAction()).toHaveFocus();
  });

  it("adds a dependency of the chosen item on this one when the direction is Blocks", async () => {
    const shell = seed();
    await open("t1");
    await rowsDrawn().toBe(2);
    await addAction().click();
    await page.getByRole("radio", { name: "Blocks" }).click();
    await page.getByRole("combobox", { name: "Item this one blocks" }).click();
    await page.getByRole("option", { name: /KEEL-4/ }).click();
    await expect.poll(() => commandsOf(shell, "add_dependency")).toEqual([
      { type: "add_dependency", from: "t1", to: "t4" },
    ]);
    await expect.poll(() => keys("blocks")).toEqual(["KEEL-3", "KEEL-4"]);
  });

  it.each([
    ["a cycle", { item: "t3", side: "Blocks", other: /KEEL-1/ }, "would close a cycle"],
    ["a pair that exists", { item: "t1", side: "Depends on", other: /KEEL-2/ }, "already has a dependency to"],
  ])("shows the core's message in a toast when it refuses %s, and changes nothing", async (_name, pick, message) => {
    const shell = seed();
    await open(pick.item);
    await rowsDrawn().toBeGreaterThan(0);
    const before = [...shell.state.dependencies];
    const shown = section().querySelectorAll("[data-slot=dependency]").length;
    await addAction().click();
    await page.getByRole("radio", { name: pick.side }).click();
    await page.getByRole("combobox", { name: /Item this one/ }).click();
    await page.getByRole("option", { name: pick.other }).click();
    await expect.element(page.getByText("Could not add the dependency", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText(message, { exact: false })).toBeInTheDocument();
    expect(shell.state.dependencies).toEqual(before);
    expect(section().querySelectorAll("[data-slot=dependency]").length).toBe(shown);
  });

  it("does not say that a dependency was not added when that cannot be told", async () => {
    const shell = seed();
    await open("t1");
    await rowsDrawn().toBe(2);
    shell.state.writeFails.set("core_execute:add_dependency", "unknown");
    await addAction().click();
    await userEvent.keyboard("{ArrowDown}");
    await page.getByRole("option", { name: /KEEL-5/ }).click();
    await expect
      .element(page.getByText("It is not known whether the change was made", { exact: true }))
      .toBeInTheDocument();
    expect(page.getByText("Could not add the dependency", { exact: true }).elements()).toHaveLength(0);
  });

  it.each([
    ["an item that was deleted since", (shell: Shell) => {
      const item = shell.state.items.find((candidate) => candidate.id === "t5");
      if (item) item.tombstone = { deleted_at: 1, deleted_by: "u" };
    }, "is deleted"],
    ["an item that moved to another project since", (shell: Shell) => shell.state.itemProjects.set("t5", "p2"), "in different projects"],
  ])("shows the core's message when the chosen item is %s", async (_name, change, message) => {
    const shell = seed();
    await open("t1");
    await rowsDrawn().toBe(2);
    await addAction().click();
    await userEvent.keyboard("{ArrowDown}");
    await expect.element(page.getByRole("option", { name: /KEEL-5/ })).toBeInTheDocument();
    change(shell);
    await page.getByRole("option", { name: /KEEL-5/ }).click();
    await expect.element(page.getByText("Could not add the dependency", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText(message, { exact: false })).toBeInTheDocument();
    expect(shell.state.dependencies).toHaveLength(2);
  });

  it("shows why the items could not be read, and reads them again on retry", async () => {
    const shell = seed();
    await open("t1");
    await rowsDrawn().toBe(2);
    shell.state.failNext.set("core_query:items", () => {
      throw { kind: "storage", message: "The index is gone." };
    });
    await addAction().click();
    await expect.element(page.getByText("The index is gone.", { exact: true })).toBeInTheDocument();
    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(picker()).toBeInTheDocument();
  });

  it("closes with Escape, popup open or closed, leaves the panel open and returns the focus to the add action", async () => {
    seed();
    await open("t1");
    await rowsDrawn().toBe(2);
    await addAction().click();
    await userEvent.keyboard("{ArrowDown}");
    await expect.element(page.getByRole("option", { name: /KEEL-4/ })).toBeInTheDocument();
    await userEvent.keyboard("{Escape}");
    await expect.poll(() => document.querySelector("[data-slot=dependency-picker]")).toBeNull();
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Write the docs");
    await expect.element(addAction()).toHaveFocus();

    // With the popup closed, Escape still cancels the picker only.
    await addAction().click();
    await page.getByRole("radio", { name: "Blocks" }).click();
    page.getByRole("combobox", { name: "Item this one blocks" }).element().focus();
    expect(document.querySelector("[role=option]")).toBeNull();
    await userEvent.keyboard("{Escape}");
    await expect.poll(() => document.querySelector("[data-slot=dependency-picker]")).toBeNull();
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Write the docs");
  });

  it("closes with Escape from a direction radio, and leaves the panel open", async () => {
    seed();
    await open("t1");
    await rowsDrawn().toBe(2);
    await addAction().click();
    await page.getByRole("radio", { name: "Blocks" }).click();
    await expect.element(page.getByRole("radio", { name: "Blocks" })).toHaveFocus();
    await userEvent.keyboard("{Escape}");
    await expect.poll(() => document.querySelector("[data-slot=dependency-picker]")).toBeNull();
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Write the docs");
    await expect.element(addAction()).toHaveFocus();
  });
});

describe("removing a dependency", () => {
  it("removes it, and the toast offers Undo, which adds the pair again", async () => {
    const shell = seed();
    await open("t1");
    await rowsDrawn().toBe(2);
    await page.getByRole("button", { name: "Remove KEEL-2 from Depends on" }).click();
    expect(await expect.poll(() => commandsOf(shell, "remove_dependency")).toEqual([
      { type: "remove_dependency", from: "t2", to: "t1" },
    ]));
    await expect.poll(() => keys("depends_on")).toEqual([]);
    await expect.element(page.getByText("Dependency removed", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText("KEEL-1 no longer waits for KEEL-2", { exact: true })).toBeInTheDocument();
    await page.getByRole("button", { name: "Undo", exact: true }).click();
    await expect.poll(() => commandsOf(shell, "add_dependency")).toEqual([
      { type: "add_dependency", from: "t2", to: "t1" },
    ]);
    await expect.poll(() => keys("depends_on")).toEqual(["KEEL-2"]);
  });

  it("removes a dependency of the Blocks group by the same pair", async () => {
    const shell = seed();
    await open("t1");
    await rowsDrawn().toBe(2);
    await page.getByRole("button", { name: "Remove KEEL-3 from Blocks" }).click();
    await expect.poll(() => commandsOf(shell, "remove_dependency")).toEqual([
      { type: "remove_dependency", from: "t1", to: "t3" },
    ]);
    await expect.poll(() => keys("blocks")).toEqual([]);
  });

  it("names the remove action in a tooltip and shows it on hover and on focus", async () => {
    seed();
    await open("t1");
    await rowsDrawn().toBe(2);
    const remove = page.getByRole("button", { name: "Remove KEEL-2 from Depends on" });
    expect(getComputedStyle(remove.element().parentElement as HTMLElement).opacity).toBe("0");
    await page.getByRole("button", { name: /^Depends on KEEL-2/ }).hover();
    await expect.poll(() => getComputedStyle(remove.element().parentElement as HTMLElement).opacity).toBe("1");
    await remove.hover();
    await expect.element(page.getByText("Remove dependency", { exact: true })).toBeVisible();
  });

  it("offers no Undo when the core left no inverse", async () => {
    const shell = seed();
    await open("t1");
    await rowsDrawn().toBe(2);
    // The end is deleted without the app being told: the removal still runs, and adding the pair would be refused.
    const t2 = shell.state.items.find((item) => item.id === "t2");
    if (t2) t2.tombstone = { deleted_at: 1, deleted_by: "u" };
    await page.getByRole("button", { name: "Remove KEEL-2 from Depends on" }).click();
    await expect.element(page.getByText("Dependency removed", { exact: true })).toBeInTheDocument();
    expect(document.body.textContent).not.toContain("Undo");
  });

  it("shows the message of a refusal or a failure in a toast and keeps the row", async () => {
    const shell = seed();
    await open("t1");
    await rowsDrawn().toBe(2);
    shell.state.failNext.set("core_execute:remove_dependency", () => {
      throw { kind: "storage", message: "The disk is full." };
    });
    await page.getByRole("button", { name: "Remove KEEL-2 from Depends on" }).click();
    await expect.element(page.getByText("Could not remove the dependency", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText("The disk is full.", { exact: true })).toBeInTheDocument();
    expect(keys("depends_on")).toEqual(["KEEL-2"]);
    expect(shell.state.dependencies.filter((row) => row.tombstone === null)).toHaveLength(2);
    expect(document.body.textContent).not.toContain("Dependency removed");
  });
});

describe("the keyboard", () => {
  const openOf = (name: RegExp) => page.getByRole("button", { name });

  it("reaches the add action by Tab and opens the picker with Enter, which has the focus", async () => {
    seed();
    await open("t1");
    await rowsDrawn().toBe(2);
    // The tab stop before the add action is the "Add child" action of the section above.
    const before = page.getByRole("button", { name: "Add child" });
    await before.element().focus();
    for (let presses = 0; presses < 12 && document.activeElement !== addAction().element(); presses++) {
      await userEvent.tab();
    }
    await expect.element(addAction()).toHaveFocus();
    await userEvent.keyboard("{Enter}");
    await expect.element(picker()).toHaveFocus();
  });

  it("chooses with arrows and Enter", async () => {
    const shell = seed();
    await open("t1");
    await rowsDrawn().toBe(2);
    addAction().element().focus();
    await userEvent.keyboard("{Enter}");
    await expect.element(picker()).toHaveFocus();
    await userEvent.keyboard("KEEL-4");
    await userEvent.keyboard("{ArrowDown}{Enter}");
    await expect.poll(() => commandsOf(shell, "add_dependency")).toEqual([
      { type: "add_dependency", from: "t4", to: "t1" },
    ]);
    await expect.element(addAction()).toHaveFocus();
  });

  it("moves from a row to its remove action by Tab, and the focus is visible on both", async () => {
    seed();
    await open("t1");
    await rowsDrawn().toBe(2);
    const row = openOf(/^Depends on KEEL-2/);
    row.element().focus();
    await userEvent.keyboard("{Tab}");
    const remove = page.getByRole("button", { name: "Remove KEEL-2 from Depends on" });
    await expect.element(remove).toHaveFocus();
    await expect.poll(() => getComputedStyle(remove.element().parentElement as HTMLElement).opacity).toBe("1");
    await userEvent.keyboard("{Shift>}{Tab}{/Shift}");
    await expect.element(row).toHaveFocus();
    const li = row.element().closest("li") as HTMLElement;
    expect(getComputedStyle(li).boxShadow).not.toBe("none");
  });

  it("removes a focused row with Delete and moves the focus to the next row", async () => {
    const shell = seed();
    await open("t1");
    await rowsDrawn().toBe(2);
    openOf(/^Depends on KEEL-2/).element().focus();
    await userEvent.keyboard("{Delete}");
    await expect.poll(() => commandsOf(shell, "remove_dependency")).toEqual([
      { type: "remove_dependency", from: "t2", to: "t1" },
    ]);
    await expect.poll(() => keys("depends_on")).toEqual([]);
    await expect.element(openOf(/^Blocks KEEL-3/)).toHaveFocus();
  });

  it("removes a row with Delete on its remove action, and sends nothing for a key that is held down", async () => {
    const shell = seed();
    await open("t1");
    await rowsDrawn().toBe(2);
    page.getByRole("button", { name: "Remove KEEL-3 from Blocks" }).element().focus();
    await userEvent.keyboard("{Delete>2/}");
    await userEvent.keyboard("{/Delete}");
    await expect.poll(() => keys("blocks")).toEqual([]);
    expect(commandsOf(shell, "remove_dependency")).toHaveLength(1);
    // With no row left below it, the focus goes to the row above.
    await expect.element(openOf(/^Depends on KEEL-2/)).toHaveFocus();
  });

  it("puts the focus on the add action when the last row is removed", async () => {
    seed();
    await open("t3");
    await rowsDrawn().toBe(1);
    openOf(/^Depends on KEEL-1/).element().focus();
    await userEvent.keyboard("{Delete}");
    await noDependencies();
    await expect.element(addAction()).toHaveFocus();
  });

  it("leaves the row alone for Delete with a modifier", async () => {
    const shell = seed();
    await open("t1");
    await rowsDrawn().toBe(2);
    openOf(/^Depends on KEEL-2/).element().focus();
    await userEvent.keyboard("{Shift>}{Delete}{/Shift}");
    await new Promise((resolve) => setTimeout(resolve, 150));
    expect(commandsOf(shell, "remove_dependency")).toEqual([]);
  });
});

describe("a read-only workspace", () => {
  it("disables the add and remove actions, and Delete removes nothing", async () => {
    const shell = seed({ readOnly: true });
    await open("t1");
    await rowsDrawn().toBe(2);
    await expect.element(addAction()).toBeDisabled();
    await expect.element(page.getByRole("button", { name: "Remove KEEL-2 from Depends on" })).toBeDisabled();
    openOf(/^Depends on KEEL-2/).element().focus();
    await userEvent.keyboard("{Delete}");
    // Nothing is sent, and no refusal of a command that was never meant to be sent is shown.
    await expectNoToast();
    expect(commandsOf(shell, "remove_dependency")).toEqual([]);
    expect(keys("depends_on")).toEqual(["KEEL-2"]);
    // Opening a row's item still works.
    await openOf(/^Depends on KEEL-2/).click();
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Design the layout");
  });

  function openOf(name: RegExp) {
    return page.getByRole("button", { name });
  }
});
