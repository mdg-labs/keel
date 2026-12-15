// The dialogs, menus and toasts are placed by the stylesheet; without it an inert backdrop can cover
// the page. With it the sidebar is hidden below the `md` breakpoint, so the tests run above it.
import "@/styles/globals.css";
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { ItemDetailPanel } from "@/features/item-detail/panel";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { WORKSPACE_INFO_KEY } from "@/lib/use-core";
import { installMockCore, node, PERSON, person, refuse, workflow, workspaceInfo } from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
import { ListView } from "@/features/list/list-view";
import { DeleteItemDialog } from "./delete-item";

type Shell = ReturnType<typeof installMockCore>;

const TODO = "s-todo";

/**
 * The project `p1` with the epic `e1` (KEEL-1) that holds the task `t1`, which holds the subtask
 * `s1`, a second task `t2` under the project and a task `t3` under `e1`.
 */
function seed(): Shell {
  const shell = installMockCore();
  const keel = node("p1", "project", "KEEL", "Keel");
  keel.workflow = "w1";
  shell.state.projects.push(keel);
  shell.state.workflows.push(
    workflow("w1", [{ id: TODO, name: "To do", category: "todo", color: "#6b7280" }]),
  );
  shell.state.people.push(person(PERSON, "Me"));
  const items: [string, "epic" | "task" | "subtask", string, string, string | null][] = [
    ["e1", "epic", "KEEL-1", "Plan the release", null],
    ["t1", "task", "KEEL-2", "Write the notes", "e1"],
    ["s1", "subtask", "KEEL-3", "Check the links", "t1"],
    ["t2", "task", "KEEL-4", "Tag the build", null],
    ["t3", "task", "KEEL-5", "Announce it", "e1"],
  ];
  for (const [id, kind, key, title, parent] of items) {
    const item = node(id, kind, key, title);
    item.status = TODO;
    shell.state.items.push(item);
    if (parent) shell.state.parents.set(id, parent);
  }
  return shell;
}

const commandsOf = (shell: Shell, key: string) =>
  shell.callsOf(key).map((call) => (call.payload as { command: unknown }).command);

const confirmButton = () => page.getByRole("button", { name: "Delete item", exact: true });

async function openDialog(id: string, onDeleted = vi.fn(), onClose = vi.fn()) {
  const shell = seed();
  const item = shell.state.items.find((candidate) => candidate.id === id);
  if (!item) throw new Error(`no item ${id}`);
  const { client } = await renderWithCore(
    <DeleteItemDialog item={item} onClose={onClose} onDeleted={onDeleted} />,
  );
  return { shell, onDeleted, onClose, client };
}

beforeEach(async () => {
  await page.viewport(1024, 768);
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

describe("the confirmation before an item is deleted", () => {
  it("names the number of items below it at every depth", async () => {
    const { shell } = await openDialog("e1");
    await expect
      .element(page.getByRole("alertdialog", { name: "Delete KEEL-1 Plan the release?" }))
      .toBeInTheDocument();
    await expect
      .element(page.getByText("It and the 3 items below it move to the trash, and you can restore them from there.", { exact: false }))
      .toBeInTheDocument();
    // The walk reads the children of the epic and of each task, and nothing of the subtask.
    const parents = shell
      .callsOf("core_query:list_children")
      .map((call) => (call.payload as { query: { parent: string } }).query.parent);
    expect(parents.sort()).toEqual(["e1", "t1", "t3"]);
  });

  it("says one item in the singular", async () => {
    await openDialog("t1");
    await expect
      .element(page.getByText("It and the 1 item below it move to the trash, and you can restore them from there.", { exact: false }))
      .toBeInTheDocument();
  });

  it("is the plain confirmation for an item without children", async () => {
    await openDialog("t2");
    await expect
      .element(page.getByText("It moves to the trash, and you can restore it from there.", { exact: true }))
      .toBeInTheDocument();
    expect(page.getByText("below it", { exact: false }).elements()).toEqual([]);
  });

  it("does not read the children of a subtask", async () => {
    const { shell } = await openDialog("s1");
    await expect
      .element(page.getByText("It moves to the trash, and you can restore it from there.", { exact: true }))
      .toBeInTheDocument();
    expect(shell.callsOf("core_query:list_children")).toEqual([]);
  });

  it("is shown before the count is known, and the count joins it", async () => {
    const shell = seed();
    let release = () => {};
    shell.state.gates.set(
      "core_query:list_children",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    const epic = shell.state.items[0];
    await renderWithCore(<DeleteItemDialog item={epic} onClose={() => {}} />);
    await expect
      .element(page.getByText("It moves to the trash with any items below it, and you can restore it from there.", { exact: false }))
      .toBeInTheDocument();
    await expect.element(confirmButton()).toBeEnabled();
    release();
    await expect
      .element(page.getByText("It and the 3 items below it move to the trash, and you can restore them from there.", { exact: false }))
      .toBeInTheDocument();
  });

  it("says its sub-items, without a number, when they could not be read", async () => {
    const shell = seed();
    shell.state.failNext.set(
      "core_query:list_children",
      refuse({ kind: "storage", message: "storage: the index is not readable" }),
    );
    const epic = shell.state.items[0];
    await renderWithCore(<DeleteItemDialog item={epic} onClose={() => {}} />);
    await expect
      .element(page.getByText("It moves to the trash with its sub-items, and you can restore it from there.", { exact: false }))
      .toBeInTheDocument();
    await expect.element(confirmButton()).toBeEnabled();
  });

  it("sends DeleteItem on confirming, then reports the deletion and closes", async () => {
    const { shell, onDeleted, onClose } = await openDialog("e1");
    await confirmButton().click();
    await expect.poll(() => commandsOf(shell, "core_execute:delete_item").length).toBe(1);
    expect(commandsOf(shell, "core_execute:delete_item")[0]).toEqual({ type: "delete_item", id: "e1" });
    await expect.poll(() => onDeleted.mock.calls.length).toBe(1);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("sends nothing on cancelling", async () => {
    const { shell, onDeleted, onClose } = await openDialog("t2");
    await page.getByRole("button", { name: "Cancel", exact: true }).click();
    await expect.poll(() => onClose.mock.calls.length).toBe(1);
    expect(commandsOf(shell, "core_execute:delete_item")).toEqual([]);
    expect(onDeleted).not.toHaveBeenCalled();
  });

  it("shows the core's refusal and stays open", async () => {
    const { shell, onDeleted, onClose } = await openDialog("t2");
    shell.state.failNext.set(
      "core_execute:delete_item",
      refuse({ kind: "validation", message: "invalid: item t2 is already deleted" }),
    );
    await confirmButton().click();
    await expect.element(page.getByRole("alert")).toHaveTextContent("invalid: item t2 is already deleted");
    expect(onDeleted).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
    await expect.element(confirmButton()).toBeEnabled();
  });
});

describe("deleting from the detail panel", () => {
  it("sends DeleteItem and closes the panel", async () => {
    const shell = seed();
    const onClose = vi.fn();
    await renderWithCore(<ItemDetailPanel itemId="t2" onClose={onClose} />);
    await page.getByRole("button", { name: "Item actions", exact: true }).click();
    await page.getByRole("menuitem", { name: "Delete…", exact: true }).click();
    await confirmButton().click();
    await expect.poll(() => commandsOf(shell, "core_execute:delete_item").length).toBe(1);
    expect(commandsOf(shell, "core_execute:delete_item")[0]).toEqual({ type: "delete_item", id: "t2" });
    await expect.poll(() => onClose.mock.calls.length).toBe(1);
  });

  it("leaves the panel open when the core refuses", async () => {
    const shell = seed();
    const onClose = vi.fn();
    shell.state.failNext.set(
      "core_execute:delete_item",
      refuse({ kind: "validation", message: "invalid: item t2 is already deleted" }),
    );
    await renderWithCore(<ItemDetailPanel itemId="t2" onClose={onClose} />);
    await page.getByRole("button", { name: "Item actions", exact: true }).click();
    await page.getByRole("menuitem", { name: "Delete…", exact: true }).click();
    await confirmButton().click();
    await expect.element(page.getByRole("alert")).toHaveTextContent("invalid: item t2 is already deleted");
    expect(onClose).not.toHaveBeenCalled();
  });

  it("removes the item parameter from the URL and the item from the list", async () => {
    seed();
    const { router } = await renderApp("/projects/p1/list?item=t2");
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Tag the build");
    await page.getByRole("button", { name: "Item actions", exact: true }).click();
    await page.getByRole("menuitem", { name: "Delete…", exact: true }).click();
    await confirmButton().click();
    await expect.element(page.getByRole("textbox", { name: "Title" })).not.toBeInTheDocument();
    expect(router.state.location.search).toEqual({});
    await expect
      .element(page.getByRole("button", { name: "Tag the build", exact: true }))
      .not.toBeInTheDocument();
  });

  it("offers Undo in the toast, which sends RestoreItem and brings the item back", async () => {
    const shell = seed();
    await renderApp("/projects/p1/list?item=t2");
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Tag the build");
    await page.getByRole("button", { name: "Item actions", exact: true }).click();
    await page.getByRole("menuitem", { name: "Delete…", exact: true }).click();
    await confirmButton().click();
    await expect.element(page.getByText("Deleted KEEL-4", { exact: true })).toBeInTheDocument();
    await expect
      .element(page.getByRole("button", { name: "Tag the build", exact: true }))
      .not.toBeInTheDocument();

    await page.getByRole("button", { name: "Undo", exact: true }).click();
    await expect.poll(() => commandsOf(shell, "core_execute:restore_item").length).toBe(1);
    expect(commandsOf(shell, "core_execute:restore_item")[0]).toEqual({ type: "restore_item", id: "t2" });
    await expect
      .element(page.getByRole("button", { name: "Tag the build", exact: true }))
      .toBeInTheDocument();
    expect(shell.state.items.find((item) => item.id === "t2")?.tombstone).toBeNull();
  });
});

describe("deleting from a list row", () => {
  async function chooseDelete(title: string) {
    const row = page.getByRole("button", { name: title, exact: true });
    await expect.element(row).toBeInTheDocument();
    await row.click({ button: "right" });
    await page.getByRole("menuitem", { name: "Delete…", exact: true }).click();
  }

  it("offers Delete in the row's context menu", async () => {
    seed();
    await renderApp("/projects/p1/list");
    const row = page.getByRole("button", { name: "Tag the build", exact: true });
    await expect.element(row).toBeInTheDocument();
    await row.click({ button: "right" });
    await expect.element(page.getByRole("menuitem", { name: "Delete…", exact: true })).toBeInTheDocument();
    await expect.element(page.getByRole("menuitem", { name: "Change status", exact: true })).toBeInTheDocument();
  });

  it("runs the same flow: the count, DeleteItem, and the row leaves the list", async () => {
    const shell = seed();
    await renderApp("/projects/p1/list");
    await chooseDelete("Plan the release");
    await expect
      .element(page.getByText("It and the 3 items below it move to the trash, and you can restore them from there.", { exact: false }))
      .toBeInTheDocument();
    await confirmButton().click();

    await expect.poll(() => commandsOf(shell, "core_execute:delete_item").length).toBe(1);
    expect(commandsOf(shell, "core_execute:delete_item")[0]).toEqual({ type: "delete_item", id: "e1" });
    await expect
      .element(page.getByRole("button", { name: "Plan the release", exact: true }))
      .not.toBeInTheDocument();
    // The items the deletion marked leave the list with it.
    await expect
      .element(page.getByRole("button", { name: "Write the notes", exact: true }))
      .not.toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Tag the build", exact: true })).toBeInTheDocument();
    await expect.element(page.getByText("Deleted KEEL-1", { exact: true })).toBeInTheDocument();
  });
});

describe("dismissing the confirmation while the command runs", () => {
  /** Holds the command until `release` is called. */
  function hold(shell: Shell) {
    let release: () => void = () => {};
    shell.state.gates.set(
      "core_execute:delete_item",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    return () => release();
  }

  const cancel = () => page.getByRole("button", { name: "Cancel", exact: true });

  it("ignores Cancel and Escape until the command is answered, then closes", async () => {
    const { shell, onDeleted, onClose } = await openDialog("t2");
    const release = hold(shell);
    await confirmButton().click();

    await expect.element(cancel()).toBeDisabled();
    await userEvent.keyboard("{Escape}");
    await new Promise((resolve) => setTimeout(resolve, 400));
    expect(onClose).not.toHaveBeenCalled();
    await expect.element(page.getByRole("alertdialog")).toBeInTheDocument();

    release();
    await expect.poll(() => onClose.mock.calls.length).toBe(1);
    expect(onDeleted).toHaveBeenCalledTimes(1);
    expect(commandsOf(shell, "core_execute:delete_item")).toHaveLength(1);
  });

  it("can be dismissed again once the command is refused", async () => {
    const { shell, onDeleted, onClose } = await openDialog("t2");
    shell.state.failNext.set(
      "core_execute:delete_item",
      refuse({ kind: "validation", message: "invalid: item t2 is already deleted" }),
    );
    const release = hold(shell);
    await confirmButton().click();
    await expect.element(cancel()).toBeDisabled();
    await userEvent.keyboard("{Escape}");
    await new Promise((resolve) => setTimeout(resolve, 400));
    expect(onClose).not.toHaveBeenCalled();

    release();
    await expect.element(page.getByRole("alert")).toHaveTextContent("invalid: item t2 is already deleted");
    await expect.element(cancel()).toBeEnabled();
    await userEvent.keyboard("{Escape}");
    await expect.poll(() => onClose.mock.calls.length).toBe(1);
    expect(onDeleted).not.toHaveBeenCalled();
  });
});

describe("in a read-only workspace", () => {
  const deleteEntry = () => page.getByRole("menuitem", { name: "Delete…", exact: true });

  it("disables Delete in the detail panel's menu and sends nothing", async () => {
    const shell = seed();
    const { client } = await renderWithCore(<ItemDetailPanel itemId="t2" onClose={vi.fn()} />);
    client.setQueryData(WORKSPACE_INFO_KEY, workspaceInfo(true));
    await page.getByRole("button", { name: "Item actions", exact: true }).click();
    await expect.element(deleteEntry()).toHaveAttribute("aria-disabled", "true");
    await deleteEntry().click({ force: true });
    expect(page.getByRole("alertdialog").elements()).toEqual([]);
    expect(shell.callsOf("core_execute")).toEqual([]);
  });

  it("disables Delete in a list row's context menu and sends nothing", async () => {
    const shell = seed();
    const { client } = await renderWithCore(<ListView onOpenItem={() => {}} onSortsChange={() => {}} projectId="p1" sorts={[]} />);
    client.setQueryData(WORKSPACE_INFO_KEY, workspaceInfo(true));
    const row = page.getByRole("button", { name: "Tag the build", exact: true });
    await expect.element(row).toBeInTheDocument();
    await row.click({ button: "right" });
    await expect.element(deleteEntry()).toHaveAttribute("aria-disabled", "true");
    await deleteEntry().click({ force: true });
    expect(page.getByRole("alertdialog").elements()).toEqual([]);
    expect(shell.callsOf("core_execute")).toEqual([]);
  });

  it("disables the button of a confirmation that was open when the workspace became read-only", async () => {
    const { shell, onDeleted, client } = await openDialog("t2");
    await expect.element(confirmButton()).toBeEnabled();
    client.setQueryData(WORKSPACE_INFO_KEY, workspaceInfo(true));
    await expect.element(confirmButton()).toBeDisabled();
    expect(shell.callsOf("core_execute")).toEqual([]);
    expect(onDeleted).not.toHaveBeenCalled();
  });
});
