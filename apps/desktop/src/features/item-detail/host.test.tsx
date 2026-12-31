// The names of the child buttons are made of spans that the stylesheet lays out as blocks.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { toastManager } from "@/components/ui/toast";
import { change, entry } from "@/features/history/test-fixtures";
import { renderApp } from "@/features/shell/render-app";
import { openWorkspace, query } from "@/lib/core";
import { installMatchMedia } from "@/test/match-media";
import { field, PERSON } from "@/test/mock-core";
import { setViewport } from "@/test/viewport";
import { seed } from "./hierarchy/test-harness";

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

describe("the hierarchy section in the detail panel of the app", () => {
  const crumb = (name: string) =>
    page.getByRole("navigation", { name: "Item path" }).getByRole("button", { name, exact: true });

  it("opens an ancestor by putting it in the URL", async () => {
    seed();
    const { router } = await renderApp("/projects/p1/list?item=s1");
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Proofread");
    await crumb("Docs epic").click();
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Docs epic");
    expect(router.state.location.search).toMatchObject({ item: "e1" });
    expect(router.state.location.pathname).toBe("/projects/p1/list");
  });

  it("opens a child of the item in the panel", async () => {
    seed();
    const { router } = await renderApp("/projects/p1/board?item=e1");
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Docs epic");
    await page.getByRole("button", { name: "Task KEEL-4 Second task", exact: true }).click();
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Second task");
    expect(router.state.location.search).toMatchObject({ item: "t2" });
    expect(router.state.location.pathname).toBe("/projects/p1/board");
  });

  it("opens the project's list and closes the panel through the project crumb", async () => {
    seed();
    const { router } = await renderApp("/projects/p1/board?item=t1");
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Write the docs");
    await crumb("Keel").click();
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p1/list");
    await expect.element(page.getByRole("textbox", { name: "Title" })).not.toBeInTheDocument();
    expect(router.state.location.search).not.toHaveProperty("item", "t1");
  });
});

describe("the layout of the detail panel of the app", () => {
  afterEach(async () => {
    await setViewport(640, 480);
  });

  for (const view of ["list", "board"]) {
    it(`opens an item from the ${view} in one column, and at 1024 by 768 shows the description`, async () => {
      await setViewport(1024, 768);
      const core = seed();
      const item = core.state.items.find((candidate) => candidate.id === "t1")!;
      item.priority = "high";
      item.start_date = "2026-03-10";
      item.due_date = "2026-04-02";
      item.assignees = [PERSON];
      const fields = ["text", "number", "date", "url", "checkbox", "person"] as const;
      core.state.fields.push(...fields.map((type, at) => field(`f${at}`, `Field ${type}`, type)));
      core.state.projects[0]!.enabled_fields = fields.map((_, at) => `f${at}`);
      // Three paragraphs, so that the rendered view draws three lines.
      core.state.descriptions.set("t1", "First line\n\nSecond line\n\nThird line");
      const { router } = await renderApp(`/projects/p1/${view}`);
      await page.getByRole("button", { name: "Write the docs", exact: true }).click();
      await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Write the docs");
      expect(router.state.location.search).toMatchObject({ item: "t1" });
      await expect.element(page.getByRole("textbox", { name: "Field text", exact: true })).toBeInTheDocument();
      await expect
        .element(page.getByRole("group", { name: "Description" }).getByText("Third line", { exact: true }))
        .toBeInTheDocument();

      expect(document.querySelector("[data-slot=drawer-popup] aside")).toBeNull();
      const sections = () =>
        [...document.querySelectorAll<HTMLElement>("section[data-slot^=item-detail-]")].map((section) => ({
          slot: section.dataset.slot,
          left: section.getBoundingClientRect().left,
          width: section.getBoundingClientRect().width,
        }));
      expect(sections().map((section) => section.slot)).toEqual([
        "item-detail-description",
        "item-detail-hierarchy",
        "item-detail-dependencies",
        "item-detail-attachments",
        "item-detail-customFields",
      ]);
      expect(new Set(sections().map((section) => `${section.left}:${section.width}`)).size).toBe(1);

      // Without scrolling, the lines of the description are what is at their place on the screen.
      const lines = [...document.querySelectorAll<HTMLElement>("[data-slot=description-view] p")];
      expect(lines).toHaveLength(3);
      // The panel slides in, so each line is measured where it is by then.
      const onScreen = (line: HTMLElement) => {
        const box = line.getBoundingClientRect();
        return box.bottom <= 768 && line.contains(document.elementFromPoint(box.left + 2, box.top + box.height / 2));
      };
      for (const line of lines) await expect.poll(() => onScreen(line)).toBe(true);
    });
  }
});

describe("the parent in the breadcrumb of the detail panel of the app", () => {
  for (const view of ["list", "board", "calendar", "gantt"]) {
    it(`moves an item that is open on the ${view} page`, async () => {
      const core = seed();
      const { router } = await renderApp(`/projects/p1/${view}?item=t1`);
      await page.getByRole("button", { name: "Parent options", exact: true }).click();
      await page.getByRole("menuitem", { name: "Change parent…" }).click();
      await page.getByRole("combobox", { name: "Parent", exact: true }).click();
      await page.getByRole("option", { name: "KEEL-2 Other epic", exact: true }).click();
      await expect
        .poll(() => core.commandsOf("move_item"))
        .toEqual([{ type: "move_item", id: "t1", new_parent: "e2", place: { type: "last" } }]);
      await expect.element(crumb("Other epic")).toBeInTheDocument();
      expect(router.state.location.pathname).toBe(`/projects/p1/${view}`);
    });
  }

  const crumb = (name: string) =>
    page.getByRole("navigation", { name: "Item path" }).getByRole("button", { name, exact: true });
});

describe("the custom fields section in the detail panel of the app", () => {
  it("shows the fields enabled for the project and sets a value through SetFieldValue", async () => {
    const core = seed();
    core.state.fields.push(field("f1", "Notes", "text"));
    core.state.projects[0]!.enabled_fields = ["f1"];
    await renderApp("/projects/p1/list?item=t1");
    const notes = page.getByRole("textbox", { name: "Notes", exact: true });
    await expect.element(notes).toHaveValue("");
    await notes.fill("Check the links");
    await userEvent.keyboard("{Enter}");
    await expect
      .poll(() => core.commandsOf("set_field_value"))
      .toEqual([{ type: "set_field_value", item: "t1", field: "f1", value: "Check the links" }]);
    await expect.element(notes).toHaveValue("Check the links");
  });

  it("opens the project's settings from the empty state", async () => {
    seed();
    const { router } = await renderApp("/projects/p1/board?item=t1");
    await expect
      .element(page.getByText("No custom fields enabled for this project"))
      .toBeInTheDocument();
    await page.getByRole("button", { name: "Open project settings" }).click();
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p1/settings");
    expect(router.state.location.search).not.toHaveProperty("item", "t1");
  });
});

describe("the history tab in the detail panel of the app", () => {
  it("asks for the history only when the tab is opened and lists the entries of the item", async () => {
    const core = seed();
    core.state.histories.set("t1", [
      entry("set_status", [change("status_id", "s-todo", "s-done")]),
      entry("create_item", [change("title", null, "Write the docs")]),
    ]);
    await renderApp("/projects/p1/list?item=t1");
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Write the docs");
    await expect.element(page.getByRole("tab", { name: "Details", selected: true })).toBeInTheDocument();
    expect(core.queriesOf("history")).toEqual([]);

    await page.getByRole("tab", { name: "History" }).click();
    await expect.element(page.getByText("Title: Write the docs", { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText("Showing 2 of 2", { exact: true })).toBeInTheDocument();
    expect(core.queriesOf("history")).toEqual([
      { type: "history", entity: { type: "node", id: "t1" }, page: { limit: 25, offset: 0 } },
    ]);

    await page.getByRole("tab", { name: "Details" }).click();
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Write the docs");
  });
});

describe("the description section in the detail panel of the app", () => {
  const editor = () => page.getByRole("textbox", { name: "Description" });
  const rendered = () => page.getByRole("group", { name: "Description" });
  /** The text the rendered view draws. */
  const drawn = () => document.querySelector("[data-slot=description-view]")?.textContent;
  /** The source the editor holds, on show or not. */
  const source = () =>
    Array.from(document.querySelectorAll("[data-slot=description-editor] .cm-line"), (line) => line.textContent).join(
      "\n",
    );
  const openEditor = async () => {
    await page.getByRole("button", { name: "Edit description" }).click();
    await expect.element(editor()).toHaveFocus();
  };
  const described = (core: ReturnType<typeof seed>) => core.commandsOf("set_description");
  const typeAtEnd = async (text: string) => {
    await openEditor();
    await userEvent.keyboard("{Control>}{End}{/Control}");
    await userEvent.keyboard(text);
  };
  const openItem = (router: Awaited<ReturnType<typeof renderApp>>["router"], id: string) =>
    router.navigate({ to: ".", search: (previous) => ({ ...previous, item: id }) });

  it("shows the description in the Details tab and saves a change through SetDescription", async () => {
    const core = seed();
    core.state.descriptions.set("t1", "# Plan\n");
    await renderApp("/projects/p1/list?item=t1");
    await expect.element(rendered()).toBeVisible();
    expect(rendered().element().querySelector("h4")?.textContent).toBe("Plan");
    await rendered().getByText("Plan").click();
    await expect.element(editor()).toHaveFocus();
    expect(source()).toBe("# Plan\n");
    await userEvent.keyboard("{Control>}{End}{/Control}");
    await userEvent.keyboard("More");
    (document.activeElement as HTMLElement).blur();
    await expect.poll(() => described(core)).toEqual([
      { type: "set_description", id: "t1", text: "# Plan\nMore" },
    ]);
    await page.getByRole("tab", { name: "History" }).click();
    await expect.element(editor()).not.toBeInTheDocument();
  });

  it("sends the pending text of an item when the History tab is opened", async () => {
    const core = seed();
    await renderApp("/projects/p1/list?item=t1");
    await expect.element(rendered()).toBeVisible();
    await typeAtEnd("typed");
    await page.getByRole("tab", { name: "History" }).click();
    await expect.poll(() => described(core)).toEqual([{ type: "set_description", id: "t1", text: "typed" }]);
    await page.getByRole("tab", { name: "Details" }).click();
    await expect.element(rendered()).toHaveTextContent("typed");
  });

  it("sends the pending text to the item it was typed for when another item opens", async () => {
    const core = seed();
    core.state.descriptions.set("t2", "Second");
    const { router } = await renderApp("/projects/p1/list?item=t1");
    await expect.element(rendered()).toBeVisible();
    await typeAtEnd("for t1");
    await openItem(router, "t2");
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Second task");
    await expect.poll(drawn).toBe("Second");
    await expect.poll(() => described(core)).toEqual([{ type: "set_description", id: "t1", text: "for t1" }]);
    // The description of the new item is not sent anywhere, and the old one's was not lost.
    expect(core.state.descriptions.get("t1")).toBe("for t1");
    expect(core.state.descriptions.get("t2")).toBe("Second");
  });

  it("closes the editor on the first Escape and the panel on the second, and sends the pending text", async () => {
    const core = seed();
    const { router } = await renderApp("/projects/p1/list?item=t1");
    await expect.element(rendered()).toBeVisible();
    await typeAtEnd("before escape");
    await userEvent.keyboard("{Escape}");
    await expect.element(rendered()).toHaveFocus();
    await expect.element(editor()).not.toBeInTheDocument();
    expect(router.state.location.search).toHaveProperty("item", "t1");
    await expect.poll(() => described(core)).toEqual([
      { type: "set_description", id: "t1", text: "before escape" },
    ]);
    await userEvent.keyboard("{Escape}");
    await expect.poll(() => router.state.location.search).not.toHaveProperty("item", "t1");
    expect(described(core)).toHaveLength(1);
  });

  it("shows the old text again when the app undoes the saved description", async () => {
    const core = seed();
    core.state.descriptions.set("t1", "Old");
    await renderApp("/projects/p1/list?item=t1");
    await expect.element(rendered()).toBeVisible();
    await typeAtEnd(" new");
    (document.activeElement as HTMLElement).blur();
    await expect.poll(() => described(core)).toHaveLength(1);
    await expect.element(rendered()).toHaveTextContent("Old new");
    await userEvent.keyboard("{Control>}z{/Control}");
    await expect.poll(drawn).toBe("Old");
    expect(described(core)).toEqual([
      { type: "set_description", id: "t1", text: "Old new" },
      { type: "set_description", id: "t1", text: "Old" },
    ]);
  });

  const closePanel = async (router: Awaited<ReturnType<typeof renderApp>>["router"]) => {
    await page.getByRole("button", { name: "Close" }).click();
    await expect.poll(() => router.state.location.search).not.toHaveProperty("item", "t1");
    await expect.element(editor()).not.toBeInTheDocument();
  };
  /** Lets the queue of the page run: what a finished read set going has been shown by the time this resolves. */
  const frames = () =>
    new Promise<void>((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve())));
  const settled = () => query({ type: "list_people" });
  /** The description of `t1` is "Old"; the panel was opened on it and closed again. */
  async function closedOnOld() {
    const core = seed();
    core.state.descriptions.set("t1", "Old");
    const { router } = await renderApp("/projects/p1/list?item=t1");
    await expect.element(rendered()).toBeVisible();
    await settled();
    await frames();
    await closePanel(router);
    return { core, router };
  }

  it("shows the text an app undo restored while the panel was closed, and keeps it when typing", async () => {
    const core = seed();
    core.state.descriptions.set("t1", "Old\nParagraph P");
    const { router } = await renderApp("/projects/p1/list?item=t1");
    await expect.element(rendered()).toBeVisible();
    await openEditor();
    await userEvent.keyboard("{Control>}{End}{/Control}{Shift>}{Home}{/Shift}{Backspace}{Backspace}");
    (document.activeElement as HTMLElement).blur();
    await expect.poll(() => described(core)).toEqual([{ type: "set_description", id: "t1", text: "Old" }]);
    await closePanel(router);
    await userEvent.keyboard("{Control>}z{/Control}");
    await expect.poll(() => core.state.descriptions.get("t1")).toBe("Old\nParagraph P");
    await openItem(router, "t1");
    await expect.poll(drawn).toContain("Paragraph P");
    await typeAtEnd("!");
    (document.activeElement as HTMLElement).blur();
    await expect.poll(() => described(core)).toHaveLength(3);
    expect(described(core)[2]).toEqual({ type: "set_description", id: "t1", text: "Old\nParagraph P!" });
    expect(core.state.descriptions.get("t1")).toBe("Old\nParagraph P!");
  });

  it("shows a change by someone else made while the panel was closed, and keeps it when typing", async () => {
    const { core, router } = await closedOnOld();
    await core.changeDescription("t1", "Old\nsomeone else");
    await openItem(router, "t1");
    await expect.poll(drawn).toContain("someone else");
    await typeAtEnd("!");
    (document.activeElement as HTMLElement).blur();
    await expect.poll(() => described(core)).toEqual([
      { type: "set_description", id: "t1", text: "Old\nsomeone else!" },
    ]);
  });

  it("shows a change made while another item was open in the panel, and keeps it when typing", async () => {
    const core = seed();
    core.state.descriptions.set("t1", "Old");
    const { router } = await renderApp("/projects/p1/list?item=t1");
    await expect.element(rendered()).toBeVisible();
    await openItem(router, "t2");
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Second task");
    await core.changeDescription("t1", "Old\nmade meanwhile");
    await openItem(router, "t1");
    await expect.poll(drawn).toContain("made meanwhile");
    await typeAtEnd("!");
    (document.activeElement as HTMLElement).blur();
    await expect.poll(() => described(core)).toEqual([
      { type: "set_description", id: "t1", text: "Old\nmade meanwhile!" },
    ]);
  });

  it("holds a save asked for right after the panel opened until the item was read, and then sends the editor's text", async () => {
    const { core, router } = await closedOnOld();
    await core.changeDescription("t1", "Old\nsomeone else");
    let release = () => {};
    core.state.lateGates.set(
      "get_item",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await openItem(router, "t1");
    // The panel shows the answer it had cached, "Old", while the reads are out.
    await expect.element(rendered()).toBeVisible();
    expect(drawn()).toBe("Old");
    await typeAtEnd("!");
    (document.activeElement as HTMLElement).blur();
    await settled();
    await frames();
    expect(described(core)).toEqual([]);
    core.state.lateGates.delete("get_item");
    release();
    await expect.poll(() => described(core)).toEqual([{ type: "set_description", id: "t1", text: "Old!" }]);
    await expect.poll(drawn).toBe("Old!");
  });

  it("saves the typed text when the panel is closed before the first read came back", async () => {
    const { core, router } = await closedOnOld();
    await core.changeDescription("t1", "Old\nsomeone else");
    let release = () => {};
    core.state.lateGates.set(
      "get_item",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await openItem(router, "t1");
    await expect.element(rendered()).toBeVisible();
    await typeAtEnd("!");
    await closePanel(router);
    await settled();
    await frames();
    expect(described(core)).toEqual([]);
    core.state.lateGates.delete("get_item");
    release();
    await expect.poll(() => described(core)).toEqual([{ type: "set_description", id: "t1", text: "Old!" }]);
  });

  it("keeps the typed text and offers a retry when the item cannot be read before it is saved", async () => {
    const { core, router } = await closedOnOld();
    await core.changeDescription("t1", "Old\nsomeone else");
    const failure = { kind: "storage", message: "storage: the read failed" } as const;
    // The read made when the section is shown fails: nothing is said while nothing is to be saved.
    core.state.failNextQuery.set("get_item:t1", failure);
    await openItem(router, "t1");
    await expect.element(rendered()).toBeVisible();
    await settled();
    await frames();
    await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
    // The read that a save asks for fails as well.
    core.state.failNextQuery.set("get_item:t1", failure);
    await typeAtEnd("!");
    (document.activeElement as HTMLElement).blur();
    await expect.element(page.getByText(/could not be read before it was saved: storage: the read failed/)).toBeVisible();
    expect(described(core)).toEqual([]);
    expect(page.getByRole("textbox", { name: "Description" }).element().textContent).toContain("Old!");
    await page.getByRole("button", { name: "Try again" }).click();
    await expect.poll(() => described(core)).toEqual([{ type: "set_description", id: "t1", text: "Old!" }]);
  });

  it("shows the text an app undo restores although the clock stepped back since it was deleted", async () => {
    const core = seed();
    core.state.descriptions.set("t1", "Old\nParagraph P");
    await renderApp("/projects/p1/list?item=t1");
    await expect.element(rendered()).toBeVisible();
    await openEditor();
    await userEvent.keyboard("{Control>}{End}{/Control}{Shift>}{Home}{/Shift}{Backspace}{Backspace}");
    (document.activeElement as HTMLElement).blur();
    await expect.poll(() => described(core)).toEqual([{ type: "set_description", id: "t1", text: "Old" }]);
    await expect.poll(drawn).toBe("Old");
    // The clock steps back; the undo writes the paragraph again, with an earlier updated_at than the deletion has.
    core.state.updatedAt = 995;
    await userEvent.keyboard("{Control>}z{/Control}");
    await expect.poll(drawn).toContain("Paragraph P");
    expect(core.state.descriptions.get("t1")).toBe("Old\nParagraph P");
    await typeAtEnd("!");
    (document.activeElement as HTMLElement).blur();
    await expect.poll(() => described(core)).toHaveLength(3);
    expect(described(core)[2]).toEqual({ type: "set_description", id: "t1", text: "Old\nParagraph P!" });
    expect(core.state.descriptions.get("t1")).toBe("Old\nParagraph P!");
  });

  it("keeps the app's undo out of the editor while it has focus", async () => {
    const core = seed();
    core.state.descriptions.set("t1", "Old");
    await renderApp("/projects/p1/list?item=t1");
    await expect.element(rendered()).toBeVisible();
    await typeAtEnd(" new");
    (document.activeElement as HTMLElement).blur();
    await expect.poll(() => described(core)).toHaveLength(1);
    await openEditor();
    await userEvent.keyboard("{Control>}z{/Control}");
    // The editor undid its own typing; the app did not run its undo of the saved command.
    await expect.poll(source).toBe("Old");
    expect(described(core)).toHaveLength(1);
  });

  it("offers the text in a toast when it cannot be saved as the panel closes", async () => {
    const core = seed();
    const { router } = await renderApp("/projects/p1/list?item=t1");
    await expect.element(rendered()).toBeVisible();
    core.state.refuseNext.set("set_description", { kind: "validation", message: "invalid: item t1 is deleted" });
    await typeAtEnd("lost?");
    await page.getByRole("button", { name: "Close" }).click();
    await expect.poll(() => router.state.location.search).not.toHaveProperty("item", "t1");
    await expect.element(page.getByText("The description of KEEL-3 was not saved")).toBeVisible();
    await expect.element(page.getByText("invalid: item t1 is deleted")).toBeVisible();
    const copy = vi.fn(() => Promise.resolve());
    vi.stubGlobal("navigator", { ...navigator, clipboard: { writeText: copy } });
    await page.getByRole("button", { name: "Copy text" }).click();
    expect(copy).toHaveBeenCalledWith("lost?");
  });

  it("does not send a text to a workspace that is open now, and offers it in a toast", async () => {
    const core = seed();
    const { router } = await renderApp("/projects/p1/list?item=t1");
    await expect.element(rendered()).toBeVisible();
    await typeAtEnd("typed before the switch");
    await openWorkspace("w2");
    await page.getByRole("button", { name: "Close" }).click();
    await expect.poll(() => router.state.location.search).not.toHaveProperty("item", "t1");
    await expect.element(page.getByText("The description of KEEL-3 was not saved")).toBeVisible();
    await expect.element(page.getByText("The workspace was switched before it was sent.")).toBeVisible();
    expect(described(core)).toEqual([]);
  });
});
