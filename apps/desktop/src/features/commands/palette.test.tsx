// The palette, the sidebar and the rows are sized by the stylesheet; with it the sidebar is hidden
// below the `md` breakpoint, so the tests run in a viewport above it.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { readRecentItems, RECENT_ITEMS_KEY, storeRecentItem } from "@/features/shell/device-state";
import { renderApp } from "@/features/shell/render-app";
import { openWorkspace } from "@/lib/core";
import { showOpenedWorkspace } from "@/lib/use-core";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node, refuse, savedView, workflow } from "@/test/mock-core";
import { PALETTE_RESULT_LIMIT } from "./item-results";

type Shell = ReturnType<typeof installMockCore>;

const TODO = "s-todo";

function task(id: string, key: string, title: string) {
  const item = node(id, "task", key, title);
  item.status = TODO;
  return item;
}

/** A shell with the projects `p1` (KEEL) and `p2` (WEB), a workflow, and the given items in `p1`. */
function seed(...items: ReturnType<typeof node>[]): Shell {
  return seedWith({}, ...items);
}

function seedWith(options: { readOnly?: boolean }, ...items: ReturnType<typeof node>[]): Shell {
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
  shell.state.items.push(...items);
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
  document.documentElement.classList.remove("dark");
});

const palette = () => page.getByRole("dialog", { name: "Command palette", exact: true });
const input = () => page.getByRole("combobox", { name: "Search items or run a command" });
const option = (name: string | RegExp) => page.getByRole("option", { name });
// An action that has a shortcut shows it beside its title, and the shortcut is part of its name.
const NEW_ITEM = "New item C";
const SWITCH_TO_BOARD = "Switch to board G B";
const SWITCH_TO_LIST = "Switch to list G L";
/** The text of the one element the locator finds, or `null` while there is none. */
function text(locator: { query: () => Element | null }): string | null {
  return locator.query()?.textContent ?? null;
}
const pressCtrlK = () => userEvent.keyboard("{Control>}k{/Control}");

/** Renders the app at `path`, waiting until the sidebar has its projects. */
async function open(path: string) {
  const rendered = await renderApp(path);
  await expect.element(page.getByRole("link", { name: /KEEL Keel/ })).toBeInTheDocument();
  return rendered;
}

/**
 * Waits until the detail panel has taken the focus, which it does a frame after it appears. A
 * palette opened before that loses the input's focus to the panel when it arrives.
 */
async function panelHasFocus() {
  await expect.poll(() => document.activeElement?.closest("[data-slot=drawer-popup]")).not.toBeNull();
}

async function openPalette() {
  await pressCtrlK();
  await expect.element(input()).toHaveFocus();
}

const searches = (shell: Shell) =>
  shell
    .callsOf("core_query:search")
    .map((call) => (call.payload as { query: Record<string, unknown> }).query);

describe("opening the palette", () => {
  it("opens on Ctrl+K from anywhere in the shell, focuses the input, and closes on Escape with the focus restored", async () => {
    seed();
    await open("/");
    const trash = page.getByRole("link", { name: "Trash", exact: true }).element() as HTMLElement;
    trash.focus();
    expect(document.activeElement).toBe(trash);

    await pressCtrlK();
    await expect.element(palette()).toBeInTheDocument();
    await expect.element(input()).toHaveFocus();

    await userEvent.keyboard("{Escape}");
    await expect.element(palette()).not.toBeInTheDocument();
    await expect.poll(() => document.activeElement).toBe(trash);
  });

  it("opens from the button of the sidebar, which shows the shortcut", async () => {
    seed();
    await open("/");
    const button = page.getByRole("button", { name: /^Command palette/ });
    await expect.poll(() => text(button)).toContain("Ctrl");
    await button.click();
    await expect.element(palette()).toBeInTheDocument();
    await expect.element(input()).toHaveFocus();
  });

  it("closes on a second Ctrl+K", async () => {
    seed();
    await open("/");
    await openPalette();
    await pressCtrlK();
    await expect.element(palette()).not.toBeInTheDocument();
  });

  it("starts empty each time it opens", async () => {
    seed();
    await open("/");
    await openPalette();
    await userEvent.keyboard("trash");
    await userEvent.keyboard("{Escape}");
    await expect.element(palette()).not.toBeInTheDocument();
    await openPalette();
    await expect.element(input()).toHaveValue("");
  });
});

describe("with the detail panel of an item open", () => {
  it("opens on Ctrl+K with the focus in the input, and Escape closes the palette and not the panel", async () => {
    seed(task("i1", "KEEL-1", "Storage layer"));
    const { router } = await renderApp("/projects/p1/list?item=i1");
    await expect.element(page.getByRole("textbox", { name: "Title" })).toBeInTheDocument();
    await panelHasFocus();
    await openPalette();
    await userEvent.keyboard("{Escape}");
    await expect.element(palette()).not.toBeInTheDocument();
    expect(router.state.location.search).toMatchObject({ item: "i1" });
    await expect.element(page.getByRole("dialog", { name: "Item details" })).toBeInTheDocument();
  });

  it("opens another item in the panel from the palette", async () => {
    seed(task("i1", "KEEL-1", "Storage layer"), task("i2", "KEEL-2", "Login"));
    const { router } = await renderApp("/projects/p1/list?item=i1");
    await expect.element(page.getByRole("textbox", { name: "Title" })).toBeInTheDocument();
    await panelHasFocus();
    await openPalette();
    await userEvent.keyboard("KEEL-2");
    await expect.element(option(/KEEL-2 Login/)).toBeInTheDocument();
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => router.state.location.search).toMatchObject({ item: "i2" });
  });
});

describe("opening the palette again", () => {
  it("starts empty when it opens while the last one is still closing", async () => {
    seed();
    await open("/");
    await openPalette();
    await userEvent.keyboard("toggle theme{Enter}");
    await pressCtrlK();
    await expect.element(input()).toHaveValue("");
    await expect.element(option("Go to Settings")).toBeInTheDocument();
  });
});

describe("the actions", () => {
  it("lists the available actions under headings when nothing is typed", async () => {
    seed();
    await open("/");
    await openPalette();
    for (const name of [
      "Go to Search /",
      "Go to Activity",
      "Go to Trash",
      "Go to Settings",
      "Go to Keel",
      "Go to Website",
      "New project",
      "Toggle theme",
      "Keyboard shortcuts ?",
    ]) {
      await expect.element(option(name)).toBeInTheDocument();
    }
  });

  it("filters by the typed text and runs the highlighted action on Enter", async () => {
    seed();
    const { router } = await open("/");
    await openPalette();
    await userEvent.keyboard("tras");
    await expect.element(option("Go to Trash")).toBeInTheDocument();
    await expect.element(option("Go to Settings")).not.toBeInTheDocument();
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => router.state.location.pathname).toBe("/trash");
    await expect.element(palette()).not.toBeInTheDocument();
  });

  it("runs an action on a click", async () => {
    seed();
    const { router } = await open("/");
    await openPalette();
    await option("Go to Activity").click();
    await expect.poll(() => router.state.location.pathname).toBe("/activity");
  });

  it("finds an action by a keyword and a project by its key", async () => {
    seed();
    await open("/");
    await openPalette();
    await userEvent.keyboard("dark");
    await expect.element(option("Toggle theme")).toBeInTheDocument();
    await userEvent.keyboard("{Control>}a{/Control}web");
    await expect.element(option("Go to Website")).toBeInTheDocument();
    await expect.element(option("Toggle theme")).not.toBeInTheDocument();
  });

  it("hides the actions that cannot run where the app is", async () => {
    seed();
    await open("/");
    await openPalette();
    await expect.element(option("New project")).toBeInTheDocument();
    await expect.element(option(NEW_ITEM)).not.toBeInTheDocument();
    await expect.element(option(SWITCH_TO_BOARD)).not.toBeInTheDocument();
    await expect.element(option(SWITCH_TO_LIST)).not.toBeInTheDocument();
  });

  it("offers New item and the other view inside a project, and not the view it is in", async () => {
    seed();
    await open("/projects/p1/list");
    await openPalette();
    await expect.element(option(NEW_ITEM)).toBeInTheDocument();
    await expect.element(option(SWITCH_TO_BOARD)).toBeInTheDocument();
    await expect.element(option(SWITCH_TO_LIST)).not.toBeInTheDocument();
  });

  it("switches from the list to the board of the project and keeps the grouping in the address", async () => {
    seed();
    const { router } = await open("/projects/p1/list?group=status");
    await openPalette();
    await userEvent.keyboard("board{Enter}");
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p1/board");
    expect(router.state.location.search).toMatchObject({ group: "status" });
    await openPalette();
    await expect.element(option(SWITCH_TO_LIST)).toBeInTheDocument();
    await expect.element(option(SWITCH_TO_BOARD)).not.toBeInTheDocument();
  });

  it.each([
    ["list", "board"],
    ["board", "list"],
  ] as const)(
    "leaves the saved view of the %s when it switches to the %s, and keeps the filter",
    async (from, to) => {
      const shell = seed();
      shell.state.views.push(savedView("v1", "In progress", { kind: from }));
      const filter = encodeURIComponent(
        JSON.stringify({ v: 1, all: [{ field: "status", is: [TODO] }] }),
      );
      const { router } = await open(`/projects/p1/${from}?view=v1&filter=${filter}`);
      await expect
        .element(page.getByRole("group", { name: "Saved view" }).getByText("In progress"))
        .toBeInTheDocument();
      await openPalette();
      await userEvent.keyboard(`${to}{Enter}`);
      await expect.poll(() => router.state.location.pathname).toBe(`/projects/p1/${to}`);
      expect(router.state.location.search).toMatchObject({
        filter: { v: 1, all: [{ field: "status", is: [TODO] }] },
      });
      expect(router.state.location.search).not.toHaveProperty("view", "v1");
      await expect.element(page.getByText("This view cannot be shown here.")).not.toBeInTheDocument();
      await expect
        .element(page.getByRole("group", { name: "Saved view" }))
        .not.toBeInTheDocument();
    },
  );

  it("goes to a project in the view that is open", async () => {
    seed();
    const { router } = await open("/projects/p1/board");
    await openPalette();
    await userEvent.keyboard("website{Enter}");
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p2/board");
  });

  it("opens the dialog of a new item in the open project, with the focus in it", async () => {
    seed();
    await open("/projects/p1/list");
    await openPalette();
    await userEvent.keyboard("new item{Enter}");
    const dialog = page.getByRole("dialog", { name: "New item", exact: true });
    await expect.element(dialog).toBeInTheDocument();
    await expect.element(palette()).not.toBeInTheDocument();
    // The palette's own dialog can still be on the page while it closes, so the dialog is the one
    // named "New item".
    await expect.element(page.getByRole("textbox", { name: "Title", exact: true })).toHaveFocus();
    expect(dialog.element().contains(document.activeElement)).toBe(true);
  });

  it("keeps what is typed right after New item while the dialog still loads, and closes nothing", async () => {
    const shell = seed();
    const { client } = await open("/projects/p1/list");
    // The fields of the project are read by the dialog only: hold them, so that it is loading.
    let release: () => void = () => {};
    shell.state.gates.set(
      "core_query:list_fields",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    client.removeQueries({
      predicate: (query) => (query.queryKey[1] as { type?: string } | undefined)?.type === "list_fields",
    });
    await openPalette();
    await userEvent.keyboard("new item{Enter}");
    const dialog = page.getByRole("dialog", { name: "New item", exact: true });
    const title = page.getByRole("textbox", { name: "Title", exact: true });
    await expect.element(title).toHaveFocus();
    expect(dialog.element().contains(document.activeElement)).toBe(true);

    await userEvent.keyboard("abc{Enter} def");
    expect(page.getByRole("status", { name: "Loading the form" }).elements()).toHaveLength(1);
    await expect.element(dialog).toBeInTheDocument();
    await expect.element(title).toHaveValue("abc def");
    expect(shell.callsOf("core_execute")).toEqual([]);

    release();
    await expect
      .element(page.getByRole("combobox", { name: /^Kind: / }))
      .toBeInTheDocument();
    await expect.element(title).toHaveValue("abc def");
    await expect.element(title).toHaveFocus();
    expect(shell.callsOf("core_execute")).toEqual([]);
  });

  it("opens the dialog of a new project", async () => {
    seed();
    await open("/");
    await openPalette();
    await userEvent.keyboard("new project{Enter}");
    await expect
      .element(page.getByRole("dialog", { name: "New project", exact: true }))
      .toBeInTheDocument();
  });

  it("toggles the theme", async () => {
    seed();
    await open("/");
    expect(document.documentElement.classList.contains("dark")).toBe(false);
    await openPalette();
    await userEvent.keyboard("toggle theme{Enter}");
    await expect.poll(() => document.documentElement.classList.contains("dark")).toBe(true);
    await openPalette();
    await userEvent.keyboard("toggle theme{Enter}");
    await expect.poll(() => document.documentElement.classList.contains("dark")).toBe(false);
  });

  it("says there are no matches for text no action and no item answers to", async () => {
    seed();
    await open("/");
    await openPalette();
    await userEvent.keyboard("zzzz");
    await expect.element(page.getByText("No matches")).toBeInTheDocument();
  });
});

describe("an item by its key", () => {
  it("opens the item a typed key names, listed first", async () => {
    const shell = seed(task("i1", "KEEL-5", "Fix login"));
    const { router } = await open("/");
    await openPalette();
    await userEvent.keyboard("keel-5");
    await expect.element(option(/KEEL-5 Fix login/)).toBeInTheDocument();
    const options = [...document.querySelectorAll("[role=option]")];
    expect(options[0]?.textContent).toContain("KEEL-5");
    // The key is asked as the core stores it, and no text search runs for it.
    expect(
      shell.callsOf("core_query:item_by_key").map((call) => (call.payload as { query: unknown }).query),
    ).toContainEqual({ type: "item_by_key", key: "KEEL-5" });
    expect(searches(shell)).toEqual([]);

    await userEvent.keyboard("{Enter}");
    await expect.poll(() => router.state.location.search).toMatchObject({ item: "i1" });
    await expect.element(palette()).not.toBeInTheDocument();
  });

  it("opens an item by a key it had before, and says which key it has now", async () => {
    const renumbered = task("i1", "KEEL-9", "Moved on");
    renumbered.key_aliases = ["KEEL-3"];
    seed(renumbered);
    const { router } = await open("/");
    await openPalette();
    await userEvent.keyboard("KEEL-3");
    await expect.element(option(/KEEL-9 Moved on/)).toBeInTheDocument();
    await expect.poll(() => text(option(/KEEL-9 Moved on/))).toContain("was KEEL-3");
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => router.state.location.search).toMatchObject({ item: "i1" });
  });

  it("says there are no matches for a key no item has", async () => {
    seed(task("i1", "KEEL-5", "Fix login"));
    await open("/");
    await openPalette();
    await userEvent.keyboard("KEEL-99");
    await expect.element(page.getByText("No matches")).toBeInTheDocument();
  });

  it("shows the failure of a lookup, and asks again on retry", async () => {
    const shell = seed(task("i1", "KEEL-5", "Fix login"));
    shell.state.failNext.set(
      "core_query:item_by_key",
      refuse({ kind: "storage", message: "the index is unreadable" }),
    );
    await open("/");
    await openPalette();
    await userEvent.keyboard("KEEL-5");
    await expect.poll(() => text(page.getByRole("alert"))).toContain("The items could not be searched");
    await expect.poll(() => text(page.getByRole("alert"))).toContain("the index is unreadable");
    await expect.element(page.getByText("No matches")).not.toBeInTheDocument();
    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(option(/KEEL-5 Fix login/)).toBeInTheDocument();
  });
});

describe("a text search", () => {
  it("runs once the typing has rested, and opens the panel of the match", async () => {
    const shell = seed(task("i1", "KEEL-1", "Storage layer"), task("i2", "KEEL-2", "Login"));
    const { router } = await open("/");
    await openPalette();
    await userEvent.keyboard("stor");
    expect(searches(shell)).toEqual([]);
    await expect.element(option(/KEEL-1 Storage layer/)).toBeInTheDocument();
    expect(searches(shell)).toHaveLength(1);
    expect(searches(shell)[0]).toMatchObject({
      type: "search",
      text: "stor",
      page: { limit: PALETTE_RESULT_LIMIT, offset: 0 },
    });
    await expect.element(option(/Login/)).not.toBeInTheDocument();

    await userEvent.keyboard("{Enter}");
    await expect.poll(() => router.state.location.search).toMatchObject({ item: "i1" });
    await expect.element(palette()).not.toBeInTheDocument();
    // The detail panel of the route shows the item.
    await expect
      .element(page.getByRole("textbox", { name: "Title" }))
      .toBeInTheDocument();
  });

  it("asks once for typing in quick succession", async () => {
    const shell = seed(task("i1", "KEEL-1", "Storage layer"));
    await open("/");
    await openPalette();
    await userEvent.keyboard("s");
    await userEvent.keyboard("t");
    await userEvent.keyboard("o");
    await expect.element(option(/Storage layer/)).toBeInTheDocument();
    expect(searches(shell).map((query) => query.text)).toEqual(["sto"]);
  });

  it("lists at most the first matches", async () => {
    seed(
      ...Array.from({ length: PALETTE_RESULT_LIMIT + 3 }, (_, index) =>
        task(`i${index}`, `KEEL-${index + 1}`, `Storage ${index + 1}`),
      ),
    );
    await open("/");
    await openPalette();
    await userEvent.keyboard("storage");
    await expect.element(option(/Storage 1$/)).toBeInTheDocument();
    expect(document.querySelectorAll("[role=option][data-slot=command-item]")).toHaveLength(
      PALETTE_RESULT_LIMIT,
    );
  });

  it("does not show the matches of the text before while the new text waits", async () => {
    const shell = seed(task("i1", "KEEL-1", "Storage layer"));
    await open("/");
    await openPalette();
    await userEvent.keyboard("storage");
    await expect.element(option(/Storage layer/)).toBeInTheDocument();
    // The search for the new text is held, so only the palette itself can take the old matches
    // off the screen: an answer for "storagex" would take them off too.
    let release: () => void = () => {};
    shell.state.gates.set("core_query:search", new Promise<void>((resolve) => (release = resolve)));
    await userEvent.keyboard("x");
    await expect.element(page.getByRole("status", { name: "Searching items" })).toBeInTheDocument();
    expect(option(/Storage layer/).elements()).toHaveLength(0);
    release();
  });

  it("shows a loading state while the core searches", async () => {
    const shell = seed(task("i1", "KEEL-1", "Storage layer"));
    let release: () => void = () => {};
    shell.state.gates.set("core_query:search", new Promise<void>((resolve) => (release = resolve)));
    await open("/");
    await openPalette();
    await userEvent.keyboard("storage");
    await expect.element(page.getByRole("status", { name: "Searching items" })).toBeInTheDocument();
    await expect.element(page.getByText("No matches")).not.toBeInTheDocument();
    release();
    await expect.element(option(/Storage layer/)).toBeInTheDocument();
    await expect.element(page.getByRole("status", { name: "Searching items" })).not.toBeInTheDocument();
  });

  it("says there are no matches when nothing is found", async () => {
    const shell = seed(task("i1", "KEEL-1", "Storage layer"));
    await open("/");
    await openPalette();
    await userEvent.keyboard("qqqq");
    await expect.element(page.getByText("No matches")).toBeInTheDocument();
    expect(searches(shell)).toHaveLength(1);
  });

  it("shows the failure of the search and not an empty list, and asks again on retry", async () => {
    const shell = seed(task("i1", "KEEL-1", "Storage layer"));
    shell.state.failNext.set(
      "core_query:search",
      refuse({ kind: "storage", message: "the index is unreadable" }),
    );
    await open("/");
    await openPalette();
    await userEvent.keyboard("storage");
    await expect.poll(() => text(page.getByRole("alert"))).toContain("The items could not be searched");
    await expect.poll(() => text(page.getByRole("alert"))).toContain("the index is unreadable");
    await expect.element(page.getByText("No matches")).not.toBeInTheDocument();
    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(option(/Storage layer/)).toBeInTheDocument();
    await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
  });

  it("keeps the actions that match listed beside a failed search", async () => {
    const shell = seed();
    shell.state.failNext.set("core_query:search", refuse({ kind: "storage", message: "broken" }));
    await open("/");
    await openPalette();
    await userEvent.keyboard("trash");
    await expect.element(page.getByRole("alert")).toBeInTheDocument();
    await expect.element(option("Go to Trash")).toBeInTheDocument();
  });

});

describe("recent items", () => {
  it("remembers an item opened from the palette", async () => {
    seed(task("i1", "KEEL-1", "Storage layer"));
    await open("/");
    await openPalette();
    await userEvent.keyboard("KEEL-1");
    await expect.element(option(/KEEL-1 Storage layer/)).toBeInTheDocument();
    await userEvent.keyboard("{Enter}");
    await expect.element(palette()).not.toBeInTheDocument();
    expect(readRecentItems("w1")).toEqual([
      { id: "i1", key: "KEEL-1", title: "Storage layer", kind: "task" },
    ]);
  });

  it("lists the recent items, latest first, when nothing is typed, and opens one", async () => {
    window.localStorage.setItem(
      RECENT_ITEMS_KEY,
      JSON.stringify({
        w1: [
          { id: "i2", key: "KEEL-2", title: "Login", kind: "task" },
          { id: "i1", key: "KEEL-1", title: "Storage layer", kind: "epic" },
        ],
      }),
    );
    seed(task("i1", "KEEL-1", "Storage layer"), task("i2", "KEEL-2", "Login"));
    const { router } = await open("/");
    await openPalette();
    await expect.element(page.getByText("Recent items")).toBeInTheDocument();
    const names = [...document.querySelectorAll("[role=option]")].map((element) => element.textContent);
    expect(names[0]).toContain("KEEL-2");
    expect(names[1]).toContain("KEEL-1");
    await option(/KEEL-1 Storage layer/).click();
    await expect.poll(() => router.state.location.search).toMatchObject({ item: "i1" });
  });

  it("keeps them per workspace and lists none of another workspace's", async () => {
    window.localStorage.setItem(
      RECENT_ITEMS_KEY,
      JSON.stringify({
        other: [{ id: "x1", key: "OLD-1", title: "Elsewhere", kind: "task" }],
      }),
    );
    seed();
    await open("/");
    await openPalette();
    await expect.element(page.getByText("Recent items")).not.toBeInTheDocument();
    await expect.element(option(/Elsewhere/)).not.toBeInTheDocument();
  });

  it("lists those of the workspace that is open now when it switches while the palette is open", async () => {
    storeRecentItem("w1", { id: "x1", key: "OLD-1", title: "First workspace", kind: "task" });
    storeRecentItem("w2", { id: "y1", key: "NEW-1", title: "Second workspace", kind: "task" });
    const shell = seed();
    shell.state.workspaces.push({
      id: "w2",
      dir: "C:\\data\\workspaces\\w2",
      name: "Second",
      read_only: false,
      problem: null,
    });
    const { client } = await open("/");
    await openPalette();
    await expect.element(option(/OLD-1 First workspace/)).toBeInTheDocument();

    await showOpenedWorkspace(client, await openWorkspace("w2"));

    await expect.element(option(/NEW-1 Second workspace/)).toBeInTheDocument();
    await expect.element(option(/OLD-1/)).not.toBeInTheDocument();
    await expect.element(palette()).toBeInTheDocument();
  });

  it("ignores stored recent items of another shape", async () => {
    window.localStorage.setItem(RECENT_ITEMS_KEY, JSON.stringify({ w1: [{ id: 1 }, "x", null] }));
    seed();
    await open("/");
    await openPalette();
    await expect.element(option("Go to Trash")).toBeInTheDocument();
    await expect.element(page.getByText("Recent items")).not.toBeInTheDocument();
  });
});

describe("the actions of a read-only workspace", () => {
  it("do not offer the ones that write, and keep the ones that go somewhere or change the app", async () => {
    const shell = seedWith({ readOnly: true });
    await open("/projects/p1/list");
    await openPalette();
    // The options the palette renders: the writes are not among them.
    await expect.element(option("Go to Trash")).toBeInTheDocument();
    const offered = page.getByRole("option").elements().map((element) => element.textContent ?? "");
    expect(offered.some((name) => name.startsWith("New item"))).toBe(false);
    expect(offered.some((name) => name.startsWith("New project"))).toBe(false);
    for (const name of ["Go to Settings", "Go to Keel", "Toggle theme", SWITCH_TO_BOARD, "Keyboard shortcuts ?"]) {
      await expect.element(option(name)).toBeInTheDocument();
    }

    await userEvent.keyboard("new");
    await expect.element(option("Go to Trash")).not.toBeInTheDocument();
    expect(page.getByRole("option").elements().map((element) => element.textContent ?? "")).not.toContainEqual(
      expect.stringMatching(/^New (item|project)/),
    );
    expect(shell.callsOf("core_execute")).toHaveLength(0);
  });

  it("offer New item and New project in a writable workspace", async () => {
    seed();
    await open("/projects/p1/list");
    await openPalette();
    await expect.element(option(NEW_ITEM)).toBeInTheDocument();
    await expect.element(option("New project")).toBeInTheDocument();
  });
});

describe("the palette against the design guide", () => {
  it("is a 10 px popup, and an action row is 32 px of a 14 px icon and a title in UI size", async () => {
    seed();
    await open("/");
    await openPalette();
    const popup = palette().element();
    const probe = document.createElement("div");
    probe.style.borderTopLeftRadius = "var(--radius-popup)";
    document.body.append(probe);
    const popupRadius = getComputedStyle(probe).borderTopLeftRadius;
    probe.remove();
    expect(popupRadius).toBe("10px");
    expect(getComputedStyle(popup).borderTopLeftRadius).toBe(popupRadius);

    // Laid-out sizes: the popup is still scaling in, which a bounding box would include.
    const row = option("Go to Trash").element() as HTMLElement;
    expect(row.offsetHeight).toBe(32);
    expect(getComputedStyle(row).fontSize).toBe("13px");
    const icon = row.querySelector("svg");
    expect(icon).not.toBeNull();
    expect(getComputedStyle(icon as Element).width).toBe("14px");
  });

  it("shows skeleton rows while the core searches, and no spinner", async () => {
    const shell = seed(task("i1", "KEEL-1", "Storage layer"));
    let release: () => void = () => {};
    shell.state.gates.set("core_query:search", new Promise<void>((resolve) => (release = resolve)));
    await open("/");
    await openPalette();
    await userEvent.keyboard("storage");
    const loading = page.getByRole("status", { name: "Searching items" });
    await expect.element(loading).toBeInTheDocument();
    expect(loading.element().querySelectorAll("[data-slot=skeleton]").length).toBeGreaterThan(0);
    expect(palette().element().querySelectorAll(".animate-spin")).toHaveLength(0);
    release();
    await expect.element(option(/Storage layer/)).toBeInTheDocument();
  });

  it("shows an icon, the line and a hint on what to try when nothing matches", async () => {
    seed();
    await open("/");
    await openPalette();
    await userEvent.keyboard("zzzz");
    const emptyState = () => palette().element().querySelector("[data-slot=empty-state]");
    await expect.poll(emptyState).not.toBeNull();
    const state = emptyState();
    expect(state?.querySelector("svg")).not.toBeNull();
    expect(state?.textContent).toContain("No matches");
    expect(state?.textContent).toContain("Try other words, or the key of an item.");
    expect(page.getByRole("option").elements()).toHaveLength(0);
  });
});
