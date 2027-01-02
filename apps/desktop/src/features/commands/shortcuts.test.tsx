// The palette, the dialogs and the sidebar are sized by the stylesheet.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup, render } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node, savedView, workflow } from "@/test/mock-core";
import { KEYMAP, stepLabel, stepsOf } from "./keymap";
import { createRegistry } from "./registry";
import { ActionRegistryProvider } from "./registry-context";
import { ShortcutsDialog } from "./shortcuts-dialog";
import { inOverlay, stepOf, takesText } from "./shortcuts";

const TODO = "s-todo";

/** A shell with the projects `p1` (KEEL) and `p2` (WEB) and one task in `p1`. */
function seed(options: { readOnly?: boolean } = {}) {
  const shell = installMockCore(options);
  for (const [id, key, title] of [
    ["p1", "KEEL", "Keel"],
    ["p2", "WEB", "Website"],
  ] as const) {
    const project = node(id, "project", key, title);
    project.workflow = "w1";
    shell.state.projects.push(project);
  }
  shell.state.workflows.push(
    workflow("w1", [{ id: TODO, name: "To do", category: "todo", color: "#6b7280" }]),
  );
  const item = node("i1", "task", "KEEL-1", "Task 1");
  item.status = TODO;
  shell.state.items.push(item);
  return shell;
}

beforeEach(async () => {
  await page.viewport(1280, 800);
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

const newItem = () => page.getByRole("dialog", { name: "New item", exact: true });
const shortcuts = () => page.getByRole("dialog", { name: "Keyboard shortcuts", exact: true });
const palette = () => page.getByRole("dialog", { name: "Command palette", exact: true });

/** Lets a key that must do nothing have its chance to. */
const settle = () => new Promise((resolve) => setTimeout(resolve, 150));

/** Renders the app at `path` and waits for the sidebar to have its projects. */
async function open(path: string) {
  const rendered = await renderApp(path);
  await expect.element(page.getByRole("link", { name: /KEEL Keel/ })).toBeInTheDocument();
  return rendered;
}

describe("the key of a press", () => {
  const press = (init: Partial<KeyboardEventInit> & { key: string }) =>
    stepOf({ ctrlKey: false, altKey: false, metaKey: false, shiftKey: false, ...init });

  it("is the key, a letter in lower case, with the modifiers before it", () => {
    expect(press({ key: "c" })).toBe("c");
    expect(press({ key: "C" })).toBe("c");
    expect(press({ key: "C", shiftKey: true })).toBe("C");
    expect(press({ key: "?", shiftKey: true })).toBe("?");
    expect(press({ key: "k", ctrlKey: true })).toBe("ctrl+k");
    expect(press({ key: "ArrowDown" })).toBe("ArrowDown");
    expect(press({ key: "ArrowDown", shiftKey: true })).toBe("shift+ArrowDown");
  });
});

describe("where a key is text", () => {
  function made(html: string): HTMLElement {
    const holder = document.createElement("div");
    holder.innerHTML = html;
    document.body.append(holder);
    return holder.firstElementChild as HTMLElement;
  }

  it.each([
    ["a text field", "<input type='text'>"],
    ["a search field", "<input type='search'>"],
    ["a text area", "<textarea></textarea>"],
    ["a select", "<select></select>"],
    ["editable content, as the description's editor is", "<div contenteditable='true'><p>x</p></div>"],
    ["a combobox", "<div role='combobox' tabindex='0'></div>"],
  ])("is %s", (_name, html) => {
    const element = made(html);
    expect(takesText(element)).toBe(true);
    expect(takesText(element.firstElementChild ?? element)).toBe(true);
    element.parentElement?.remove();
  });

  it.each([
    ["a button", "<button>Go</button>"],
    ["a link", "<a href='/x'>Go</a>"],
    ["content that is not editable", "<div contenteditable='false'>x</div>"],
  ])("is not %s", (_name, html) => {
    const element = made(html);
    expect(takesText(element)).toBe(false);
    element.parentElement?.remove();
  });

  it("is a select only while its list is open", () => {
    const element = made(
      "<button role='combobox' data-select-trigger aria-expanded='false'><span>To do</span></button>",
    );
    expect(takesText(element)).toBe(false);
    expect(takesText(element.firstElementChild)).toBe(false);
    element.setAttribute("aria-expanded", "true");
    expect(takesText(element)).toBe(true);
    element.parentElement?.remove();
  });

  it("has no target to be text in when the key has none", () => {
    expect(takesText(null)).toBe(false);
  });

  it("is left to a dialog, a menu and a list of options", () => {
    for (const role of ["dialog", "alertdialog", "menu", "listbox"]) {
      const element = made(`<div role='${role}'><button>Go</button></div>`);
      expect(inOverlay(element.firstElementChild), role).toBe(true);
      element.parentElement?.remove();
    }
    const plain = made("<div><button>Go</button></div>");
    expect(inOverlay(plain.firstElementChild)).toBe(false);
    plain.parentElement?.remove();
  });
});

describe("the shortcuts that run an action", () => {
  it("opens the dialog of a new item with c in a project, with the focus in it", async () => {
    seed();
    await open("/projects/p1/list");
    await userEvent.keyboard("c");
    await expect.element(newItem()).toBeInTheDocument();
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveFocus();
    // The key that opened the dialog is not typed into it.
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("");
  });

  it("opens no dialog with c in a read-only workspace, and still goes to the board with g and b", async () => {
    const shell = seed({ readOnly: true });
    const { router } = await open("/projects/p1/list");
    await userEvent.keyboard("c");
    await settle();
    expect(newItem().elements()).toEqual([]);
    await userEvent.keyboard("gb");
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p1/board");
    expect(shell.callsOf("core_execute")).toHaveLength(0);
  });

  it("opens no dialog with c where there is no project", async () => {
    seed();
    await open("/");
    await userEvent.keyboard("c");
    await settle();
    expect(newItem().elements()).toEqual([]);
  });

  it("goes to the board with g and b, and back to the list with g and l", async () => {
    seed();
    const { router } = await open("/projects/p1/list?group=status");
    await userEvent.keyboard("gb");
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p1/board");
    expect(router.state.location.search).toMatchObject({ group: "status" });
    await userEvent.keyboard("gl");
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p1/list");
  });

  it.each([
    ["list", "board", "gb"],
    ["board", "list", "gl"],
  ] as const)(
    "leaves the saved view of the %s with %s, and keeps the filter",
    async (from, to, keys) => {
      const shell = seed();
      shell.state.views.push(savedView("v1", "In progress", { kind: from }));
      const filter = encodeURIComponent(
        JSON.stringify({ v: 1, all: [{ field: "status", is: [TODO] }] }),
      );
      const { router } = await open(`/projects/p1/${from}?view=v1&filter=${filter}`);
      await expect
        .element(page.getByRole("group", { name: "Saved view" }).getByText("In progress"))
        .toBeInTheDocument();
      await userEvent.keyboard(keys);
      await expect.poll(() => router.state.location.pathname).toBe(`/projects/p1/${to}`);
      expect(router.state.location.search).toMatchObject({
        filter: { v: 1, all: [{ field: "status", is: [TODO] }] },
      });
      expect(router.state.location.search).not.toHaveProperty("view", "v1");
      await expect.element(page.getByText("This view cannot be shown here.")).not.toBeInTheDocument();
    },
  );

  it("does not go anywhere for g and a key that continues no sequence, and starts again after it", async () => {
    seed();
    const { router } = await open("/projects/p1/board");
    await userEvent.keyboard("gxl");
    await settle();
    expect(router.state.location.pathname).toBe("/projects/p1/board");
    await userEvent.keyboard("ggl");
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p1/list");
  });

  it("does not run g and l where the view is the one open, and leaves the page as it is", async () => {
    seed();
    const { router } = await open("/projects/p1/list");
    await userEvent.keyboard("gl");
    await settle();
    expect(router.state.location.pathname).toBe("/projects/p1/list");
  });

  it("goes to the search with / and focuses its field", async () => {
    seed();
    const { router } = await open("/projects/p1/list");
    await userEvent.keyboard("/");
    await expect.poll(() => router.state.location.pathname).toBe("/search");
    const field = page.getByRole("searchbox", { name: "Search items" });
    await expect.element(field).toHaveFocus();
    // The slash is not typed into the field either.
    await expect.element(field).toHaveValue("");
  });

  it("focuses the field of a search that is open already with /", async () => {
    seed();
    await open("/search");
    const field = page.getByRole("searchbox", { name: "Search items" });
    await expect.element(field).toHaveFocus();
    (page.getByRole("link", { name: "Trash", exact: true }).element() as HTMLElement).focus();
    await userEvent.keyboard("/");
    await expect.element(field).toHaveFocus();
  });

  it("opens the shortcuts dialog with ?, and Esc closes it", async () => {
    seed();
    await open("/projects/p1/list");
    await userEvent.keyboard("?");
    await expect.element(shortcuts()).toBeInTheDocument();
    await userEvent.keyboard("{Escape}");
    await expect.element(shortcuts()).not.toBeInTheDocument();
  });

  it("opens the shortcuts dialog from the palette", async () => {
    seed();
    await open("/");
    await userEvent.keyboard("{Control>}k{/Control}");
    await expect.element(palette()).toBeInTheDocument();
    await expect
      .element(page.getByRole("option", { name: /Keyboard shortcuts/ }))
      .toBeInTheDocument();
    await userEvent.keyboard("shortcuts{Enter}");
    await expect.element(shortcuts()).toBeInTheDocument();
    await expect.element(palette()).not.toBeInTheDocument();
  });

  it("shows the shortcut of an action beside it in the palette", async () => {
    seed();
    await open("/projects/p1/list");
    await userEvent.keyboard("{Control>}k{/Control}");
    const row = page.getByRole("option", { name: /^New item/ });
    await expect.element(row).toBeInTheDocument();
    expect(row.element().querySelector("[data-slot=shortcut-hint]")?.textContent).toBe("C");
    const board = page.getByRole("option", { name: /^Switch to board/ });
    expect(
      [...board.element().querySelectorAll("[data-slot=shortcut-hint]")].map(
        (hint) => hint.textContent,
      ),
    ).toEqual(["G", "B"]);
  });

  it("leaves Ctrl+K to the palette", async () => {
    seed();
    await open("/projects/p1/list");
    await userEvent.keyboard("{Control>}k{/Control}");
    await expect.element(palette()).toBeInTheDocument();
    expect(shortcuts().elements()).toEqual([]);
    expect(newItem().elements()).toEqual([]);
  });
});

describe("the keys that are text", () => {
  it("do not run an action in the search field", async () => {
    seed();
    await open("/search");
    const field = page.getByRole("searchbox", { name: "Search items" });
    await expect.element(field).toHaveFocus();
    await userEvent.keyboard("c/g?b");
    await expect.element(field).toHaveValue("c/g?b");
    expect(shortcuts().elements()).toEqual([]);
  });

  it("do not run an action in the palette's field", async () => {
    seed();
    await open("/projects/p1/list");
    await userEvent.keyboard("{Control>}k{/Control}");
    await expect.element(palette()).toBeInTheDocument();
    await userEvent.keyboard("c?gl");
    await expect
      .element(page.getByRole("combobox", { name: "Search items or run a command" }))
      .toHaveValue("c?gl");
    expect(newItem().elements()).toEqual([]);
    expect(shortcuts().elements()).toEqual([]);
  });

  it("do not run an action in the field of the item's panel", async () => {
    seed();
    const { router } = await renderApp("/projects/p1/list?item=i1");
    const title = page.getByRole("textbox", { name: "Title" });
    await expect.element(title).toBeInTheDocument();
    (title.element() as HTMLElement).focus();
    await userEvent.keyboard("?c/");
    await settle();
    expect(shortcuts().elements()).toEqual([]);
    expect(newItem().elements()).toEqual([]);
    expect(router.state.location.pathname).toBe("/projects/p1/list");
  });

  it("do not run an action on a control inside a dialog", async () => {
    seed();
    await open("/projects/p1/list");
    await userEvent.keyboard("c");
    await expect.element(newItem()).toBeInTheDocument();
    (page.getByRole("button", { name: "Cancel", exact: true }).element() as HTMLElement).focus();
    await userEvent.keyboard("?");
    await settle();
    expect(shortcuts().elements()).toEqual([]);
    expect(newItem().elements()).toHaveLength(1);
  });
});

describe("the shortcuts dialog", () => {
  it("lists the shortcut of every registered action, and the keys of the list and of the places that handle their own", async () => {
    seed();
    await open("/projects/p1/list");
    await userEvent.keyboard("?");
    const dialog = shortcuts();
    await expect.element(dialog).toBeInTheDocument();
    for (const entry of KEYMAP) {
      const row = dialog.getByRole("listitem").filter({ hasText: entry.title });
      await expect.element(row.first()).toBeInTheDocument();
      const hints = [...row.first().element().querySelectorAll("[data-slot=shortcut-hint]")].map(
        (hint) => hint.textContent,
      );
      expect(hints, entry.id).toEqual(
        entry.keys.flatMap((way) => stepsOf(way).flatMap(stepLabel)),
      );
    }
  });

  it("lists an action that a feature registers with a shortcut, and none that has no shortcut", async () => {
    const registry = createRegistry();
    registry.register([
      { id: "a", title: "Archive it", group: "Test", shortcut: ["Ctrl", "Shift", "A"], run: () => {} },
      { id: "b", title: "Hidden away", group: "Test", run: () => {} },
    ]);
    await render(
      <ActionRegistryProvider registry={registry}>
        <ShortcutsDialog onOpenChange={() => {}} open />
      </ActionRegistryProvider>,
    );
    const row = shortcuts().getByRole("listitem").filter({ hasText: "Archive it" });
    await expect.element(row).toBeInTheDocument();
    expect(
      [...row.element().querySelectorAll("[data-slot=shortcut-hint]")].map((hint) => hint.textContent),
    ).toEqual(["Ctrl", "Shift", "A"]);
    expect(shortcuts().getByText("Hidden away").elements()).toEqual([]);
  });

  it("shows a sequence one key after the other", async () => {
    seed();
    await open("/projects/p1/board");
    await userEvent.keyboard("?");
    const row = shortcuts().getByRole("listitem").filter({ hasText: "Switch to list" });
    await expect.element(row).toBeInTheDocument();
    expect(row.element().textContent).toBe("Switch to listGthenL");
  });
});
