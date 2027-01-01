// The frame, the placeholder and the alert are laid out by the stylesheet, and the editor takes its
// colours from the theme tokens it defines.
import { clearMocks } from "@tauri-apps/api/mocks";
import { openUrl } from "@tauri-apps/plugin-opener";
import { Marked } from "marked";
import { StrictMode, useEffect, useState } from "react";
import { afterEach, beforeEach, describe, expect, it, onTestFinished, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { toastManager } from "@/components/ui/toast";
import { commands } from "@/lib/bindings.gen";
import { openWorkspace, query } from "@/lib/core";
import { WORKSPACE_INFO_KEY } from "@/lib/use-core";
import { workspaceInfo } from "@/test/mock-core";
import { expectNeverShown } from "@/test/toast-absence";
import { installMatchMedia } from "@/test/match-media";
import { renderWithCore } from "@/test/render-core";
import { seed } from "../hierarchy/test-harness";
import { ItemDetailPanel } from "../panel";
import { descriptionSlot, type LoadEditor } from "./description-section";
import { SAVE_DELAY_MS } from "./use-save";

type Core = ReturnType<typeof seed>;

vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn() }));

/** Never fires in a test: a save in these tests comes from losing focus, or from the panel going away. */
const NEVER = 3_600_000;

/**
 * A typing pause longer than the runner moves a held clock in one test: while the timers are held,
 * it ends only if the test moves the clock by this much.
 */
const HELD_PAUSE = 60_000;

type HarnessProps = {
  itemId: string;
  load?: LoadEditor;
  delay?: number;
  /** Receives a function that closes the panel the way a parent does, without any input that moves focus. */
  onCloser?: (close: () => void) => void;
};

function Harness({ itemId, load, delay, onCloser }: HarnessProps) {
  const [open, setOpen] = useState<string | undefined>(itemId);
  useEffect(() => onCloser?.(() => setOpen(undefined)), [onCloser]);
  return (
    <ItemDetailPanel
      itemId={open}
      onClose={() => setOpen(undefined)}
      slots={{ description: descriptionSlot({ load, delay }) }}
    />
  );
}

/** Opens the panel; `readOnly` has it know the workspace is read-only, as the shell does once it has opened it. */
async function open(
  options: Omit<Partial<HarnessProps>, "itemId"> & { itemId?: string; strict?: boolean; readOnly?: boolean } = {},
) {
  const { itemId = "t1", strict = false, readOnly = false, ...rest } = options;
  const panel = <Harness itemId={itemId} {...rest} />;
  const { client } = await renderWithCore(strict ? <StrictMode>{panel}</StrictMode> : panel);
  if (readOnly) client.setQueryData(WORKSPACE_INFO_KEY, workspaceInfo(true));
  return client;
}

const editor = () => page.getByRole("textbox", { name: "Description" });
const rendered = () => page.getByRole("group", { name: "Description" });
const editButton = () => page.getByRole("button", { name: "Edit description" });
const renderedElement = () => document.querySelector<HTMLElement>("[data-slot=description-view]");
const editorShown = () => editorElement()?.checkVisibility() ?? false;
const editorElement = () => document.querySelector<HTMLElement>('[aria-label="Description"][role="textbox"]');
const shownText = () =>
  Array.from(editorElement()?.querySelectorAll(".cm-line") ?? [], (line) => line.textContent).join("\n");

/** Waits until every request made so far has been answered, so a command that was sent has been recorded. */
const settled = () => query({ type: "list_people" });

const described = (core: Core) => core.commandsOf("set_description");
const sentTexts = (core: Core) => described(core).map((command) => (command as { text: string }).text);
const blur = () => (document.activeElement as HTMLElement).blur();

async function openEditing(text: string, delay = NEVER) {
  const core = seed();
  core.state.descriptions.set("t1", text);
  await open({ delay });
  await expect.element(rendered()).toBeVisible();
  return core;
}

/** Puts the focus into the editor, by way of the header's action when the rendered view is on show. */
async function focusEditor() {
  // The view takes the editor's place right after the focus has left it.
  await frames();
  if (editorShown()) await userEvent.click(editor());
  else await editButton().click();
}

async function typeAtEnd(text: string) {
  await focusEditor();
  await userEvent.keyboard("{Control>}{End}{/Control}");
  await userEvent.keyboard(text);
}

/**
 * Holds the timers, the saver's typing pause among them. `keyboard` does not move the held clock.
 * A pending locator or pointer command, such as `click` or `fill`, moves it with real time, and a
 * retried `expect.poll` by 50 ms a try (`expect.element` polls the same way). A pause that such a
 * step must not end is `HELD_PAUSE`.
 */
const holdTimers = () => vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });

/**
 * `typeAtEnd` with no typing pause ending between two keys, and none left running: what leaves the
 * editor next sends the whole text.
 */
async function typeAtOnce(text: string) {
  holdTimers();
  await typeAtEnd(text);
  vi.useRealTimers();
}

beforeEach(() => {
  installMatchMedia(false);
  vi.mocked(openUrl).mockReset().mockResolvedValue(undefined);
});

afterEach(async () => {
  vi.useRealTimers();
  await cleanup();
  clearMocks();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("the description section", () => {
  const openRendered = async (text: string) => {
    const core = seed();
    core.state.descriptions.set("t1", text);
    await open();
    await expect.element(rendered()).toBeVisible();
    return core;
  };
  const view = () => renderedElement() as HTMLElement;

  it("shows headings, emphasis, lists, task lists, quotes, code and links formatted, without their marks", async () => {
    await openRendered(
      [
        "# Goals",
        "",
        "Make it *fast* and **small**, ~~never~~ with `cargo`.",
        "",
        "- alpha",
        "- beta",
        "  - nested",
        "",
        "3. third",
        "4. fourth",
        "",
        "- [ ] open",
        "- [x] closed",
        "",
        "> quoted",
        "",
        "```sh",
        "make run",
        "```",
        "",
        "| Name | Size |",
        "|:-----|-----:|",
        "| core | 1 |",
        "",
        "Read [the docs](https://example.com/docs).",
      ].join("\n"),
    );
    const texts = (selector: string) => Array.from(view().querySelectorAll(selector), (node) => node.textContent);
    expect(texts("h4")).toEqual(["Goals"]);
    expect(texts("em")).toEqual(["fast"]);
    expect(texts("strong")).toEqual(["small"]);
    expect(texts("del")).toEqual(["never"]);
    expect(texts("p code")).toEqual(["cargo"]);
    expect(texts("ul > li > span:not([role])")).toEqual(["alpha", "beta", "nested", "open", "closed"]);
    expect(texts("ul ul > li")).toEqual(["nested"]);
    expect(texts("ol > li")).toEqual(["third", "fourth"]);
    expect(view().querySelector("ol")?.getAttribute("start")).toBe("3");
    const boxes = page.getByRole("checkbox");
    expect(boxes.elements().map((box) => [box.getAttribute("aria-label"), box.getAttribute("aria-checked")])).toEqual([
      ["Not done", "false"],
      ["Done", "true"],
    ]);
    expect(texts("blockquote p")).toEqual(["quoted"]);
    expect(texts("pre code")).toEqual(["make run"]);
    expect(texts("th")).toEqual(["Name", "Size"]);
    expect(texts("td")).toEqual(["core", "1"]);
    expect(texts("a")).toEqual(["the docs"]);
    expect(view().textContent).not.toMatch(/[#*~`>|[\]]/);
    expect(view().textContent).toContain("Read the docs (https://example.com/docs).");
    expect(editorShown()).toBe(false);
    for (const [selector, list] of [["ul", "disc"], ["ol", "decimal"]] as const) {
      expect(getComputedStyle(view().querySelector(selector)!).listStyleType).toBe(list);
    }
  });

  it("sets the rendered text in Body size and has no box until it is focused", async () => {
    await openRendered("Some text");
    expect(getComputedStyle(view()).fontSize).toBe("14px");
    expect(getComputedStyle(view()).lineHeight).toBe("22px");
    expect(getComputedStyle(view()).borderTopColor).toBe("rgba(0, 0, 0, 0)");
    // Focus that comes from the keyboard draws the ring.
    page.getByRole("button", { name: "Edit description" }).element().focus();
    await userEvent.tab();
    await expect.element(rendered()).toHaveFocus();
    await expect.poll(() => getComputedStyle(view()).borderTopColor).not.toBe("rgba(0, 0, 0, 0)");
  });

  it("sets the editor in Body size and has a box around it while it is focused", async () => {
    await openRendered("Some text");
    await focusEditor();
    const scroller = document.querySelector(".cm-scroller") as HTMLElement;
    expect(getComputedStyle(scroller).fontSize).toBe("14px");
    expect(getComputedStyle(scroller).lineHeight).toBe("22px");
    const frame = () => document.querySelector("[data-slot=description-frame]") as HTMLElement;
    await expect.poll(() => getComputedStyle(frame()).borderTopColor).not.toBe("rgba(0, 0, 0, 0)");
  });

  it("starts with a 28 px section header with the name in weight 600 and the Edit action", async () => {
    await openRendered("Text");
    const header = document.querySelector("[data-slot=item-detail-description] [data-slot=panel-section-header]");
    expect(header?.getBoundingClientRect().height).toBe(28);
    const heading = page.getByRole("heading", { name: "Description" }).element();
    expect(getComputedStyle(heading).fontWeight).toBe("600");
    expect(getComputedStyle(heading).fontSize).toBe("13px");
    expect(Array.from(header!.querySelectorAll("button"), (button) => button.getAttribute("aria-label"))).toEqual([
      "Edit description",
    ]);
    await focusEditor();
    // The action is not offered while the editor is open.
    await expect.element(editButton()).not.toBeInTheDocument();
    expect(header?.getBoundingClientRect().height).toBe(28);
  });

  it("opens the editor with the same source on a click, with the caret where the text was clicked", async () => {
    const core = await openRendered("Intro\n\n**backup** step");
    await rendered().getByText("backup", { exact: true }).click({ position: { x: 1, y: 8 } });
    await expect.element(editor()).toHaveFocus();
    expect(shownText()).toBe("Intro\n\n**backup** step");
    await userEvent.keyboard("X");
    expect(shownText()).toBe("Intro\n\n**Xbackup** step");
    blur();
    await expect.poll(() => sentTexts(core)).toEqual(["Intro\n\n**Xbackup** step"]);
  });

  it("opens the editor on Enter without typing a line break, and by the Edit action", async () => {
    const core = await openRendered("Source");
    view().focus();
    await userEvent.keyboard("{Enter}");
    await expect.element(editor()).toHaveFocus();
    await settled();
    expect(shownText()).toBe("Source");
    await userEvent.keyboard("{Escape}");
    await expect.element(rendered()).toHaveFocus();
    await editButton().click();
    await expect.element(editor()).toHaveFocus();
    expect(shownText()).toBe("Source");
    expect(described(core)).toEqual([]);
  });

  it("returns to the rendered view on Escape, with the focus on it, and closes the panel on the next one", async () => {
    const core = await openRendered("Old");
    await typeAtOnce(" **new**");
    await userEvent.keyboard("{Escape}");
    await expect.element(rendered()).toHaveFocus();
    expect(editorShown()).toBe(false);
    expect(view().querySelector("strong")?.textContent).toBe("new");
    await expect.poll(() => sentTexts(core)).toEqual(["Old **new**"]);
    await expect.element(page.getByRole("textbox", { name: "Title" })).toBeVisible();
    await userEvent.keyboard("{Escape}");
    await expect.element(page.getByRole("textbox", { name: "Title" })).not.toBeInTheDocument();
    await settled();
    expect(sentTexts(core)).toEqual(["Old **new**"]);
  });

  it("returns to the rendered view when Tab leaves the editor, and leaves the focus where Tab put it", async () => {
    const core = seed();
    core.state.descriptions.set("t1", "Old");
    await renderWithCore(
      <ItemDetailPanel
        itemId="t1"
        onClose={() => {}}
        slots={{ description: descriptionSlot({ delay: NEVER }), hierarchy: <button type="button">Below</button> }}
      />,
    );
    await expect.element(rendered()).toBeVisible();
    await typeAtEnd("!");
    await userEvent.tab();
    await expect.element(page.getByRole("button", { name: "Below" })).toHaveFocus();
    await expect.element(rendered()).toBeVisible();
    expect(editorShown()).toBe(false);
    expect(view().textContent).toBe("Old!");
    await expect.poll(() => sentTexts(core)).toEqual(["Old!"]);
  });

  it("lets a click that takes the focus from the editor reach what was clicked", async () => {
    const core = seed();
    // Twenty lines in the editor are one paragraph in the view, so the content below moves up.
    core.state.descriptions.set("t1", Array.from({ length: 20 }, (_, line) => `line ${line}`).join("\n"));
    const clicked = vi.fn();
    await renderWithCore(
      <ItemDetailPanel
        itemId="t1"
        onClose={() => {}}
        slots={{
          description: descriptionSlot({ delay: NEVER }),
          hierarchy: (
            <button onClick={clicked} type="button">
              Below
            </button>
          ),
        }}
      />,
    );
    await expect.element(rendered()).toBeVisible();
    await focusEditor();
    await page.getByRole("button", { name: "Below" }).click({ delay: 100 });
    expect(clicked).toHaveBeenCalledOnce();
    await expect.element(rendered()).toBeVisible();
    expect(editorShown()).toBe(false);
  });

  it("keeps the editor open while the window as a whole loses the focus", async () => {
    await openRendered("Old");
    await focusEditor();
    // What a window that goes to the background sends: a blur that leaves the element the active one.
    editorElement()?.dispatchEvent(new FocusEvent("blur"));
    await frames();
    expect(editorShown()).toBe(true);
    await expect.element(editor()).toHaveFocus();
  });

  it("keeps the editor on a save that fails, and gives it the focus the view held", async () => {
    const core = await openRendered("Text");
    let release: () => void = () => {};
    core.state.commandGates.set(
      "set_description",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    core.state.refuseNext.set("set_description", { kind: "storage", message: "storage: disk is full" });
    await typeAtEnd("!");
    await userEvent.keyboard("{Escape}");
    await expect.element(rendered()).toHaveFocus();
    core.state.commandGates.delete("set_description");
    release();
    await expect.element(page.getByText("storage: disk is full")).toBeVisible();
    await expect.element(editor()).toHaveFocus();
    expect(renderedElement()?.checkVisibility()).toBe(false);
    await expect.element(editButton()).not.toBeInTheDocument();
    expect(shownText()).toBe("Text!");
    // The button goes away with the failure; the focus stays with the text.
    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
    await expect.element(editor()).toHaveFocus();
    await expect.poll(() => sentTexts(core)).toEqual(["Text!", "Text!"]);
  });

  it("does not say that a save failed when it cannot be told whether it was made", async () => {
    const add = vi.spyOn(toastManager, "add");
    const core = await openRendered("Text");
    core.state.refuseNext.set("set_description", { kind: "outcome_unknown", message: "storage: not known" });
    // Leaving the editor is to send the text: a save that failed with the editor still open would
    // have the Escape close the panel.
    await typeAtOnce("!");
    await userEvent.keyboard("{Escape}");
    await expect
      .element(page.getByText("It is not known whether the description was saved", { exact: true }))
      .toBeVisible();
    expect(page.getByText("The description could not be saved", { exact: true }).elements()).toHaveLength(0);

    // The section goes with the text still unsent.
    await page.getByRole("button", { name: "Close" }).click();
    await expect.element(page.getByRole("textbox", { name: "Title" })).not.toBeInTheDocument();
    await vi.waitFor(() =>
      expect(add).toHaveBeenCalledWith(
        expect.objectContaining({
          title: expect.stringMatching(/^It is not known whether the description of .* was saved$/),
        }),
      ),
    );
  });

  it("does not take the focus when a save fails after the user went elsewhere", async () => {
    const core = await openRendered("Text");
    core.state.refuseNext.set("set_description", { kind: "storage", message: "storage: disk is full" });
    await typeAtEnd("!");
    await page.getByRole("textbox", { name: "Title" }).click();
    await expect.element(page.getByText("storage: disk is full")).toBeVisible();
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveFocus();
    expect(editorShown()).toBe(true);
  });

  it("invites a description when there is none, and opens the editor from the invitation", async () => {
    await openRendered("");
    await expect.element(rendered()).toHaveTextContent("Add a description. Markdown is supported.");
    await rendered().getByText("Add a description. Markdown is supported.").click();
    await expect.element(editor()).toHaveFocus();
  });

  it("does not open the editor when text of the view is selected", async () => {
    await openRendered("A sentence to copy.");
    const range = document.createRange();
    range.selectNodeContents(view());
    window.getSelection()!.removeAllRanges();
    window.getSelection()!.addRange(range);
    view().dispatchEvent(new MouseEvent("click", { bubbles: true }));
    await frames();
    expect(editorShown()).toBe(false);
  });

  it.each([
    ["quotes, far", `${">".repeat(5000)} deep`],
    ["lists, far", `${"- ".repeat(5000)}deep`],
    ["quotes", `${">".repeat(200)} deep`],
    ["lists", `${"- ".repeat(60)}deep`],
  ])("shows the source of %s nested too deeply to be formatted", async (_name, source) => {
    await openRendered(source);
    expect(view().textContent).toBe(source);
  });

  const table = (size: number) => `${"|a".repeat(size)}|\n${"|-".repeat(size)}|\n${"|\n".repeat(size)}`;

  it.each([
    ["a table of 250,000 cells", table(500)],
    ["a table of 4,000,000 cells", table(2000)],
    ["more elements than are drawn", `${table(130)}\n${"`a` ".repeat(2_000)}`],
    ["one long address for very many links", `[r]: https://a.example/${"x".repeat(2_000)}\n\n${"[a][r] ".repeat(100)}`],
    ["more text than is parsed", "word ".repeat(3_001)],
  ])("shows the source of a description with %s", async (_name, source) => {
    await openRendered(source);
    expect(view().textContent).toBe(source);
    expect(view().querySelector("table, ul, a")).toBeNull();
  });

  it("formats a long description of ordinary prose and lists", async () => {
    const part = "## Part\n\nThe **panel** keeps its *draft*, see [the notes](https://example.com/notes).\n\n- one\n- two\n\n";
    await openRendered(part.repeat(140));
    expect(view().querySelectorAll("h5")).toHaveLength(140);
    expect(view().querySelectorAll("li")).toHaveLength(280);
  });

  // The parser reads a line that continues a list or a quote again at every level.
  const continued = (marker: string, levels: number) => `${marker.repeat(levels)}a\n${"b\n".repeat(49_000)}`;

  it.each([
    ["40 lists written with -", continued("- ", 40)],
    ["40 lists written with *", continued("* ", 40)],
    ["40 lists written with numbers", continued("1. ", 40)],
    ["10 lists", continued("- ", 10)],
    ["40 quotes", continued("> ", 40)],
    ["quotes in lists", continued("> - ", 20)],
  ])("does not give the parser lines that continue %s past the longest text", async (_name, source) => {
    const lexer = vi.spyOn(Marked.prototype, "lexer");
    await openRendered(source);
    expect(view().textContent).toBe(source);
    expect(view().querySelector("ul, ol, blockquote")).toBeNull();
    expect(lexer).not.toHaveBeenCalled();
  });

  it("gives the parser a text of 15,000 characters and no longer one", async () => {
    const lexer = vi.spyOn(Marked.prototype, "lexer");
    const longest = "word ".repeat(3_000);
    await openRendered(longest);
    expect(lexer).toHaveBeenCalledWith(longest);
    await cleanup();
    clearMocks();
    lexer.mockClear();
    await openRendered(`${longest}a`);
    expect(view().textContent).toBe(`${longest}a`);
    expect(lexer).not.toHaveBeenCalled();
  });

  it("formats what is nested a dozen deep", async () => {
    await openRendered(`${">".repeat(12)} quoted\n\n${"- ".repeat(12)}listed`);
    expect(view().querySelectorAll("blockquote")).toHaveLength(12);
    expect(view().querySelectorAll("ul")).toHaveLength(12);
  });
});

describe("saving", () => {
  it("sends nothing when the section is opened and closed without an edit", async () => {
    const core = await openEditing("Some text\n");
    await focusEditor();
    blur();
    await page.getByRole("button", { name: "Close" }).click();
    await expect.element(page.getByRole("textbox", { name: "Title" })).not.toBeInTheDocument();
    await settled();
    expect(described(core)).toEqual([]);
  });

  it("sends exactly one SetDescription with the full text when the editor loses focus", async () => {
    const core = await openEditing("First line\n\nSecond line\n");
    await typeAtEnd("Third");
    expect(described(core)).toEqual([]);
    blur();
    await expect.poll(() => described(core)).toHaveLength(1);
    expect(described(core)).toEqual([
      { type: "set_description", id: "t1", text: "First line\n\nSecond line\nThird" },
    ]);
    // A save is a command, not a query of the client: there is no state to wait on for its answer.
    await expectNeverShown(page.getByRole("alert"));
  });

  it("sends nothing when the typed text is typed away again", async () => {
    const core = await openEditing("Same\n");
    await typeAtEnd("x");
    await userEvent.keyboard("{Backspace}");
    blur();
    await settled();
    expect(described(core)).toEqual([]);
  });

  it("sends one command for text typed in several strokes once typing pauses, and not before", async () => {
    const core = seed();
    core.state.descriptions.set("t1", "Start");
    await open();
    await expect.element(rendered()).toBeVisible();
    await focusEditor();
    await userEvent.keyboard("{Control>}{End}{/Control}");
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    await userEvent.keyboard("abc");
    await vi.advanceTimersByTimeAsync(SAVE_DELAY_MS - 100);
    await settled();
    expect(described(core)).toEqual([]);
    await userEvent.keyboard("d");
    await vi.advanceTimersByTimeAsync(SAVE_DELAY_MS - 100);
    await settled();
    expect(described(core)).toEqual([]);
    await vi.advanceTimersByTimeAsync(200);
    vi.useRealTimers();
    await expect.poll(() => described(core)).toHaveLength(1);
    expect(described(core)).toEqual([{ type: "set_description", id: "t1", text: "Startabcd" }]);
  });

  it("sends the text of the editor once more when it was typed while a save was running", async () => {
    const core = await openEditing("Start");
    let release: () => void = () => {};
    core.state.commandGates.set(
      "set_description",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await typeAtEnd("1");
    blur();
    await expect.poll(() => core.calls.filter((call) => call.command === "core_execute")).toHaveLength(1);
    await focusEditor();
    await userEvent.keyboard("2");
    blur();
    await settled();
    expect(described(core)).toHaveLength(1);
    core.state.commandGates.delete("set_description");
    release();
    await expect.poll(() => described(core)).toHaveLength(2);
    expect(described(core).map((command) => (command as { text: string }).text)).toEqual(["Start1", "Start12"]);
  });

  it("sends the text typed while a save was running when that save fails", async () => {
    const core = await openEditing("Start");
    let release: () => void = () => {};
    core.state.commandGates.set(
      "set_description",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    core.state.refuseNext.set("set_description", { kind: "storage", message: "storage: disk is full" });
    await typeAtEnd("1");
    blur();
    await expect.poll(() => core.calls.filter((call) => call.command === "core_execute")).toHaveLength(1);
    await focusEditor();
    await userEvent.keyboard("2");
    blur();
    await settled();
    expect(described(core)).toHaveLength(1);
    core.state.commandGates.delete("set_description");
    release();
    await expect.poll(() => described(core)).toHaveLength(2);
    expect(described(core).map((command) => (command as { text: string }).text)).toEqual(["Start1", "Start12"]);
    // The answer of the second save is a command's, not a query of the client: nothing to wait on.
    await expectNeverShown(page.getByRole("alert"));
    expect(shownText()).toBe("Start12");
  });

  it("sends the pending text when the panel is closed, for the item it belongs to", async () => {
    const core = await openEditing("Text");
    await typeAtEnd(" more");
    await page.getByRole("button", { name: "Close" }).click();
    await expect.poll(() => described(core)).toHaveLength(1);
    expect(described(core)).toEqual([{ type: "set_description", id: "t1", text: "Text more" }]);
  });

  it("sends the pending text for its item when the section goes away without the editor being blurred", async () => {
    let close = () => {};
    const core = seed();
    core.state.descriptions.set("t1", "Text");
    await open({
      delay: NEVER,
      onCloser: (closer) => {
        close = closer;
      },
    });
    await expect.element(rendered()).toBeVisible();
    await typeAtEnd(" more");
    // Removing a focused element blurs it before the section's cleanup runs, which would send the
    // text by the blur path. The blur is held back from the editor, so only the cleanup can send.
    const blurred = vi.fn();
    const frame = document.querySelector("[data-slot=description-editor]") as HTMLElement;
    frame.addEventListener("blur", (event) => event.stopPropagation(), true);
    editorElement()?.addEventListener("blur", blurred);
    expect(document.activeElement).toBe(editorElement());
    close();
    await expect.element(page.getByRole("textbox", { name: "Description" })).not.toBeInTheDocument();
    await expect.poll(() => described(core)).toHaveLength(1);
    expect(described(core)).toEqual([{ type: "set_description", id: "t1", text: "Text more" }]);
    expect(blurred).not.toHaveBeenCalled();
  });

  it("sends the pending text when the window is hidden for good", async () => {
    const core = await openEditing("Text");
    await typeAtEnd("!");
    window.dispatchEvent(new Event("pagehide"));
    await expect.poll(() => described(core)).toHaveLength(1);
    expect(described(core)).toEqual([{ type: "set_description", id: "t1", text: "Text!" }]);
  });

  it("keeps the typed text and shows the refusal with a retry when a save fails", async () => {
    const core = await openEditing("Text");
    core.state.refuseNext.set("set_description", {
      kind: "validation",
      message: "invalid: item t1 is deleted",
    });
    await typeAtEnd(" typed");
    blur();
    await expect.element(page.getByRole("alert")).toBeVisible();
    await expect.element(page.getByText("invalid: item t1 is deleted")).toBeVisible();
    expect(shownText()).toBe("Text typed");
    await expect.poll(() => editorElement()?.getAttribute("aria-invalid")).toBe("true");
    expect(described(core)).toHaveLength(1);

    // Nothing is sent again by itself: not when focus leaves again, not when time passes.
    await focusEditor();
    blur();
    await settled();
    expect(described(core)).toHaveLength(1);

    await page.getByRole("button", { name: "Try again" }).click();
    await expect.poll(() => described(core)).toHaveLength(2);
    expect(described(core)[1]).toEqual({ type: "set_description", id: "t1", text: "Text typed" });
    await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
    expect(shownText()).toBe("Text typed");
    await expect.poll(() => editorElement()?.getAttribute("aria-invalid")).toBeNull();
  });

  it("sends again when the text of a failed save is edited", async () => {
    const core = await openEditing("Text");
    core.state.refuseNext.set("set_description", { kind: "storage", message: "storage: disk is full" });
    await typeAtEnd("1");
    blur();
    await expect.element(page.getByText("storage: disk is full")).toBeVisible();
    await typeAtEnd("2");
    await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
    blur();
    await expect.poll(() => described(core)).toHaveLength(2);
    expect(described(core)[1]).toEqual({ type: "set_description", id: "t1", text: "Text12" });
  });
});

describe("in a read-only workspace", () => {
  async function openReadOnly(text: string, delay = 20) {
    const core = seed();
    core.state.descriptions.set("t1", text);
    await open({ delay, readOnly: true });
    if (text) await expect.element(rendered()).toBeVisible();
    await expect.poll(() => editorElement()?.getAttribute("aria-readonly")).toBe("true");
    return core;
  }

  it("shows the rendered view and no way to edit", async () => {
    const core = await openReadOnly("Some **text**\nSecond line");
    expect(renderedElement()?.querySelector("strong")?.textContent).toBe("text");
    await expect.element(editButton()).not.toBeInTheDocument();
    expect(renderedElement()?.tabIndex).toBe(-1);
    await userEvent.click(rendered());
    renderedElement()?.focus();
    await userEvent.keyboard("{Enter}typed");
    await frames();
    expect(editorShown()).toBe(false);
    await page.getByRole("button", { name: "Close" }).click();
    await expect.element(page.getByRole("textbox", { name: "Title" })).not.toBeInTheDocument();
    await settled();
    expect(core.calls.filter((call) => call.command === "core_execute")).toEqual([]);
  });

  it("invites no description for an item that has none", async () => {
    await openReadOnly("");
    await expect.element(page.getByRole("heading", { name: "Description" })).toBeVisible();
    await expect.element(rendered()).not.toBeInTheDocument();
    expect(renderedElement()?.checkVisibility()).toBe(false);
    expect(editorShown()).toBe(false);
  });

  it("keeps a text typed before the workspace became read-only out of the core, and offers it in a toast", async () => {
    const add = vi.spyOn(toastManager, "add");
    const core = seed();
    core.state.descriptions.set("t1", "Text");
    const client = await open({ delay: HELD_PAUSE });
    await expect.element(rendered()).toBeVisible();
    holdTimers();
    await typeAtEnd(" more");
    // The workspace turns read-only before the debounce has run.
    client.setQueryData(WORKSPACE_INFO_KEY, workspaceInfo(true));
    await expect.poll(() => editorElement()?.getAttribute("aria-readonly")).toBe("true");
    await vi.advanceTimersByTimeAsync(HELD_PAUSE);
    vi.useRealTimers();
    blur();
    await page.getByRole("button", { name: "Close" }).click();
    await expect.element(page.getByRole("textbox", { name: "Title" })).not.toBeInTheDocument();
    await settled();
    expect(described(core)).toEqual([]);
    expect(add).toHaveBeenCalledWith(
      expect.objectContaining({
        title: expect.stringMatching(/^The description of .* was not saved$/),
        description: "The workspace is read-only.",
      }),
    );
  });

  describe("when it turns read-only while a save runs", () => {
    /**
     * Holds the save of "Start1", types "2" and blurs so that a second save is asked for while the
     * first runs, turns the workspace read-only and lets the first save end (refused when `refuse`
     * is set).
     */
    async function readOnlyDuringSave(refuse: boolean) {
      const core = seed();
      core.state.descriptions.set("t1", "Start");
      const client = await open({ delay: 200 });
      await expect.element(rendered()).toBeVisible();
      let release: () => void = () => {};
      core.state.commandGates.set(
        "set_description",
        new Promise<void>((resolve) => {
          release = resolve;
        }),
      );
      if (refuse) core.state.refuseNext.set("set_description", { kind: "storage", message: "storage: disk is full" });
      await typeAtEnd("1");
      blur();
      await expect.poll(() => described(core)).toHaveLength(1);
      await focusEditor();
      await userEvent.keyboard("2");
      blur();
      await settled();
      client.setQueryData(WORKSPACE_INFO_KEY, workspaceInfo(true));
      await expect.poll(() => editorElement()?.getAttribute("aria-readonly")).toBe("true");
      core.state.commandGates.delete("set_description");
      release();
      return { core, client };
    }

    it("sends no second command, and sends the text typed meanwhile once the workspace is writable", async () => {
      const { core, client } = await readOnlyDuringSave(false);
      await expect.poll(() => core.state.descriptions.get("t1")).toBe("Start1");
      await new Promise((resolve) => setTimeout(resolve, 400));
      await settled();
      expect(described(core)).toHaveLength(1);
      expect(shownText()).toBe("Start12");
      // The text is not the core's yet: it is not drawn as the description.
      expect(editorShown()).toBe(true);
      expect(renderedElement()?.checkVisibility()).toBe(false);

      client.setQueryData(WORKSPACE_INFO_KEY, workspaceInfo(false));
      await expect.poll(() => described(core)).toHaveLength(2);
      expect(described(core).map((command) => (command as { text: string }).text)).toEqual(["Start1", "Start12"]);
      await expect.poll(() => core.state.descriptions.get("t1")).toBe("Start12");
      await expect.element(rendered()).toHaveTextContent("Start12");
    });

    it("does the same when the save that was running fails", async () => {
      const { core, client } = await readOnlyDuringSave(true);
      await expect.element(page.getByText("storage: disk is full")).toBeVisible();
      await new Promise((resolve) => setTimeout(resolve, 400));
      await settled();
      expect(described(core)).toHaveLength(1);
      expect(shownText()).toBe("Start12");

      client.setQueryData(WORKSPACE_INFO_KEY, workspaceInfo(false));
      await expect.poll(() => described(core)).toHaveLength(2);
      expect(described(core).map((command) => (command as { text: string }).text)).toEqual(["Start1", "Start12"]);
      await expect.poll(() => core.state.descriptions.get("t1")).toBe("Start12");
      await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
    });
  });

  it("cannot be typed into once the workspace is read-only, and then shows the rendered view", async () => {
    const core = seed();
    core.state.descriptions.set("t1", "Text");
    const client = await open({ delay: NEVER });
    await expect.element(rendered()).toBeVisible();
    await focusEditor();
    client.setQueryData(WORKSPACE_INFO_KEY, workspaceInfo(true));
    await expect.poll(() => editorElement()?.getAttribute("aria-readonly")).toBe("true");
    await userEvent.keyboard("typed{Backspace}{Enter}{Delete}");
    expect(shownText()).toBe("Text");
    blur();
    await expect.element(rendered()).toBeVisible();
    expect(editorShown()).toBe(false);
    await settled();
    expect(described(core)).toEqual([]);
  });

  it("can be typed into in a writable workspace", async () => {
    const core = await openEditing("Text");
    await typeAtEnd("!");
    expect(shownText()).toBe("Text!");
    expect(editorElement()?.getAttribute("aria-readonly")).toBeNull();
    blur();
    await expect.poll(() => described(core)).toHaveLength(1);
  });
});

/** Lets the queue of the page run: what a finished read set going has been shown by the time this resolves. */
const frames = () =>
  new Promise<void>((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve())));

const pause = (time: number) => new Promise((resolve) => setTimeout(resolve, time));

/** Waits until the item has been read after the first `before` reads, and the answer has been dealt with. */
async function readAfter(core: Core, before: number) {
  await expect.poll(() => core.queriesOf("get_item").length).toBeGreaterThan(before);
  await settled();
  await frames();
}

/** Another writer sets `text`, and the read of it is answered. */
async function otherWrites(core: Core, text: string) {
  const before = core.queriesOf("get_item").length;
  await core.changeDescription("t1", text);
  await readAfter(core, before);
}

describe("a change of the core while the text is edited", () => {
  const BASE = "Alpha\n\nBeta\n\nGamma";

  it("shows the change at once when nothing is being typed and sends nothing", async () => {
    const core = await openEditing(BASE);
    await core.changeDescription("t1", "ALPHA\n\nBeta\n\nGamma");
    await expect.poll(shownText).toBe("ALPHA\n\nBeta\n\nGamma");
    await settled();
    expect(described(core)).toEqual([]);
  });

  it("keeps the typed text and the caret, and sends the editor's text over a change above it", async () => {
    const core = await openEditing(BASE);
    await focusEditor();
    // The caret goes to the end of "Beta", the third line, and "!" is typed there.
    await userEvent.keyboard("{Control>}{Home}{/Control}{ArrowDown}{ArrowDown}{End}");
    await userEvent.keyboard("!");
    await otherWrites(core, "ALPHA, LONGER\n\nBeta\n\nGamma");
    expect(shownText()).toBe("Alpha\n\nBeta!\n\nGamma");
    expect(document.activeElement).toBe(editorElement());
    await userEvent.keyboard("?");
    expect(shownText()).toBe("Alpha\n\nBeta!?\n\nGamma");
    expect(described(core)).toEqual([]);
    blur();
    await expect.poll(() => sentTexts(core)).toEqual(["Alpha\n\nBeta!?\n\nGamma"]);
    await settled();
    await frames();
    expect(core.state.descriptions.get("t1")).toBe("Alpha\n\nBeta!?\n\nGamma");
    expect(shownText()).toBe("Alpha\n\nBeta!?\n\nGamma");
  });

  it.each([
    ["on blur", async () => blur()],
    ["once typing pauses", async () => void (await vi.advanceTimersByTimeAsync(HELD_PAUSE))],
    ["when the panel is closed", async () => page.getByRole("button", { name: "Close" }).click()],
  ])("sends exactly the editor's text %s after a change by someone else", async (_name, save) => {
    const core = await openEditing("Alpha\nBeta", HELD_PAUSE);
    holdTimers();
    await typeAtEnd("!");
    await otherWrites(core, "ALPHA\nBeta");
    expect(shownText()).toBe("Alpha\nBeta!");
    await save();
    vi.useRealTimers();
    await expect.poll(() => sentTexts(core)).toEqual(["Alpha\nBeta!"]);
    await settled();
    await frames();
    expect(core.state.descriptions.get("t1")).toBe("Alpha\nBeta!");
  });

  it("does not bring a change that its save overwrote back into the editor when focus leaves", async () => {
    const core = await openEditing("Alpha\nBeta", HELD_PAUSE);
    holdTimers();
    await typeAtEnd("!");
    await otherWrites(core, "Alpha\nBeta\nRemote line");
    await vi.advanceTimersByTimeAsync(HELD_PAUSE);
    vi.useRealTimers();
    await expect.poll(() => sentTexts(core)).toEqual(["Alpha\nBeta!"]);
    await settled();
    await frames();
    blur();
    await settled();
    await frames();
    expect(shownText()).toBe("Alpha\nBeta!");
    expect(core.state.descriptions.get("t1")).toBe("Alpha\nBeta!");
    expect(described(core)).toHaveLength(1);
  });

  it("sends the editor's text once typing pauses, without the editor losing focus", async () => {
    const core = seed();
    core.state.descriptions.set("t1", BASE);
    await open();
    await expect.element(rendered()).toBeVisible();
    await focusEditor();
    await userEvent.keyboard("{Control>}{End}{/Control}");
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    await userEvent.keyboard("!");
    await core.changeDescription("t1", "ALPHA\n\nBeta\n\nGamma");
    await vi.waitFor(async () => {
      await vi.advanceTimersByTimeAsync(SAVE_DELAY_MS);
      expect(described(core)).toHaveLength(1);
    });
    vi.useRealTimers();
    expect(sentTexts(core)).toEqual(["Alpha\n\nBeta\n\nGamma!"]);
    expect(shownText()).toBe("Alpha\n\nBeta\n\nGamma!");
    expect(document.activeElement).toBe(editorElement());
  });

  it("leaves the text and the caret alone while it has focus with nothing typed, and takes the change over on blur", async () => {
    const core = await openEditing(BASE, 100);
    await focusEditor();
    await userEvent.keyboard("{Control>}{Home}{/Control}{ArrowDown}{ArrowDown}{End}");
    const caret = () => [window.getSelection()?.anchorNode?.textContent, window.getSelection()?.anchorOffset];
    expect(caret()).toEqual(["Beta", 4]);
    await otherWrites(core, "ALPHA, LONGER\n\nBeta\n\nGamma");
    await pause(400);
    expect(shownText()).toBe(BASE);
    expect(caret()).toEqual(["Beta", 4]);
    expect(described(core)).toEqual([]);
    blur();
    await expect.poll(shownText).toBe("ALPHA, LONGER\n\nBeta\n\nGamma");
    await pause(400);
    await settled();
    expect(described(core)).toEqual([]);
  });

  it("sends nothing for typing that is taken back by hand, and takes over on blur what arrived meanwhile", async () => {
    const core = await openEditing("abc", 100);
    holdTimers();
    await typeAtEnd("x");
    await userEvent.keyboard("{Backspace}");
    await otherWrites(core, "remote");
    // A save that was still scheduled would go out here.
    await vi.advanceTimersByTimeAsync(400);
    expect(shownText()).toBe("abc");
    vi.useRealTimers();
    blur();
    await expect.poll(shownText).toBe("remote");
    await settled();
    expect(described(core)).toEqual([]);
  });

  it("keeps the text it holds when focus returns, also when a read asked for earlier is delivered then", async () => {
    const core = await openEditing("abc");
    const late = gate();
    core.state.lateGates.set("get_item", late.held);
    const before = core.queriesOf("get_item").length;
    await core.changeDescription("t1", "remote");
    await expect.poll(() => core.queriesOf("get_item").length).toBeGreaterThan(before);
    await focusEditor();
    core.state.lateGates.delete("get_item");
    late.release();
    await settled();
    await frames();
    expect(shownText()).toBe("abc");
    blur();
    await expect.poll(shownText).toBe("remote");
    await settled();
    expect(described(core)).toEqual([]);
  });

  it("keeps what was typed when the change is in the same line, and saves it", async () => {
    const core = await openEditing(BASE);
    await typeAtEnd("!");
    await core.changeDescription("t1", "Alpha\n\nBeta\n\nGamma, remote");
    // The refresh is answered once the section has been asked again.
    await expect.poll(() => core.queriesOf("get_item").length).toBeGreaterThan(1);
    await settled();
    await frames();
    expect(shownText()).toBe("Alpha\n\nBeta\n\nGamma!");
    blur();
    await expect.poll(() => described(core)).toHaveLength(1);
    expect(described(core)).toEqual([{ type: "set_description", id: "t1", text: "Alpha\n\nBeta\n\nGamma!" }]);
  });

  it("keeps the undo history of the editor when it takes a change over, which is no undo step", async () => {
    const core = await openEditing(BASE);
    await typeAtEnd("!");
    blur();
    await expect.poll(() => described(core)).toHaveLength(1);
    await settled();
    await frames();
    await otherWrites(core, "ALPHA\n\nBeta\n\nGamma!");
    await expect.poll(shownText).toBe("ALPHA\n\nBeta\n\nGamma!");
    await focusEditor();
    await userEvent.keyboard("{Control>}z{/Control}");
    expect(shownText()).toBe("ALPHA\n\nBeta\n\nGamma");
  });

  it("shows the old text when the core goes back to it after the text was saved", async () => {
    const core = await openEditing("Old");
    await typeAtEnd(" new");
    blur();
    await expect.poll(() => described(core)).toHaveLength(1);
    await expect.poll(() => core.queriesOf("get_item").length).toBeGreaterThan(1);
    await core.changeDescription("t1", "Old");
    await expect.poll(shownText).toBe("Old");
    await settled();
    expect(described(core)).toHaveLength(1);
  });
});

function gate(): { held: Promise<void>; release: () => void } {
  let release = () => {};
  const held = new Promise<void>((resolve) => {
    release = resolve;
  });
  return { held, release };
}

describe("reads of the core while a save runs", () => {
  it("does not bring back text that was typed away while its save was still running", async () => {
    const core = await openEditing("abc", 150);
    const read = gate();
    const ack = gate();
    core.state.lateGates.set("get_item", read.held);
    core.state.ackGates.set("set_description", ack.held);
    await typeAtEnd("x");
    blur();
    await expect.poll(() => described(core)).toHaveLength(1);
    // The save's own read has been asked for and is not shown yet; the answer to the save is not there either.
    await expect.poll(() => core.queriesOf("get_item").length).toBeGreaterThan(1);
    await focusEditor();
    await userEvent.keyboard("{Control>}{End}{/Control}{Backspace}");
    expect(shownText()).toBe("abc");
    core.state.lateGates.delete("get_item");
    read.release();
    await settled();
    await frames();
    expect(shownText()).toBe("abc");
    core.state.ackGates.delete("set_description");
    ack.release();
    await expect.poll(() => described(core)).toHaveLength(2);
    expect(described(core)[1]).toEqual({ type: "set_description", id: "t1", text: "abc" });
    await settled();
    await frames();
    expect(core.state.descriptions.get("t1")).toBe("abc");
    expect(shownText()).toBe("abc");
  });

  it("does not take a read that shows the state from before an acknowledged save for a change by someone else", async () => {
    const core = await openEditing("abc");
    const applied = gate();
    const stale = gate();
    core.state.commandGates.set("set_description", applied.held);
    await typeAtEnd("x");
    blur();
    await expect.poll(() => described(core)).toHaveLength(1);
    // A read that is answered with the text from before the save, and delivered after it.
    core.state.lateGates.set("get_item", stale.held);
    await core.emitChange([{ type: "item", id: "t1" }]);
    await expect.poll(() => core.queriesOf("get_item").length).toBeGreaterThan(1);
    core.state.suppressEvents = true;
    core.state.commandGates.delete("set_description");
    applied.release();
    await expect.poll(() => core.state.descriptions.get("t1")).toBe("abcx");
    await settled();
    core.state.lateGates.delete("get_item");
    stale.release();
    await settled();
    await frames();
    expect(shownText()).toBe("abcx");
    core.state.suppressEvents = false;
    await core.emitChange([{ type: "item", id: "t1" }]);
    await frames();
    expect(shownText()).toBe("abcx");
    await settled();
    expect(described(core)).toHaveLength(1);
    expect(core.state.descriptions.get("t1")).toBe("abcx");
  });

  it.each([
    ["the same updated_at as the text just saved", 1_000],
    ["a lower updated_at than the text just saved", 995],
  ])("shows a change by someone else with %s", async (_name, updatedAt) => {
    const core = await openEditing("abc");
    await typeAtEnd("x");
    blur();
    await expect.poll(() => described(core)).toHaveLength(1);
    await expect.poll(() => core.queriesOf("get_item").length).toBeGreaterThan(1);
    await settled();
    await frames();
    core.state.updatedAt = updatedAt;
    await core.changeDescription("t1", "abcx\nsomeone else");
    await expect.poll(shownText).toBe("abcx\nsomeone else");
    await settled();
    expect(described(core)).toHaveLength(1);
    // Typing goes on from the text that is shown, and is saved with the change kept.
    await typeAtEnd("!");
    blur();
    await expect.poll(() => described(core)).toHaveLength(2);
    expect(described(core)[1]).toEqual({ type: "set_description", id: "t1", text: "abcx\nsomeone else!" });
  });

  it("keeps the text being typed when another process changes the description and the event names no entity", async () => {
    const core = await openEditing("Alpha\n\nBeta");
    await typeAtEnd("!");
    const reads = core.queriesOf("get_item").length;
    core.state.descriptions.set("t1", "ALPHA\n\nBeta");
    core.state.items.find((item) => item.id === "t1")!.audit.updated_at = 2_000;
    await core.emitChange();
    await readAfter(core, reads);
    expect(shownText()).toBe("Alpha\n\nBeta!");
    expect(described(core)).toEqual([]);
    blur();
    await expect.poll(() => sentTexts(core)).toEqual(["Alpha\n\nBeta!"]);
  });

  it("keeps the text being typed when an event that names no entity brings no change of the description", async () => {
    const core = await openEditing("abc");
    await typeAtEnd("x");
    const reads = core.queriesOf("get_item").length;
    await core.emitChange();
    await expect.poll(() => core.queriesOf("get_item").length).toBeGreaterThan(reads);
    await settled();
    await frames();
    expect(shownText()).toBe("abcx");
    blur();
    await expect.poll(() => described(core)).toHaveLength(1);
    expect(described(core)).toEqual([{ type: "set_description", id: "t1", text: "abcx" }]);
  });

  describe("a write by someone else that goes back to an earlier text while a save runs", () => {
    /**
     * "abc" is saved as "abcx" and the core has applied it and not answered. The read that the
     * save's own change raised is out, computed from "abcx"; then someone else writes "abc" back,
     * and that read is answered first: it shows the text the saver started from.
     */
    async function restoredDuringSave() {
      const core = await openEditing("abc");
      const ack = gate();
      const own = gate();
      core.state.ackGates.set("set_description", ack.held);
      core.state.lateGates.set("get_item", own.held);
      await typeAtEnd("x");
      blur();
      await expect.poll(() => described(core)).toHaveLength(1);
      await expect.poll(() => core.queriesOf("get_item").length).toBeGreaterThan(1);
      await settled();
      core.state.lateGates.delete("get_item");
      await core.changeDescription("t1", "abc");
      await settled();
      await frames();
      own.release();
      await settled();
      await frames();
      return { core, ack };
    }

    it("shows the text it went back to once the save is answered", async () => {
      const { core, ack } = await restoredDuringSave();
      core.state.ackGates.delete("set_description");
      ack.release();
      await expect.poll(shownText).toBe("abc");
      await settled();
      expect(described(core)).toHaveLength(1);
      expect(core.state.descriptions.get("t1")).toBe("abc");
    });

    it("saves the next edit on the text it went back to", async () => {
      const { core, ack } = await restoredDuringSave();
      core.state.ackGates.delete("set_description");
      ack.release();
      await expect.poll(shownText).toBe("abc");
      await typeAtEnd("!");
      blur();
      await expect.poll(() => described(core)).toHaveLength(2);
      expect(described(core)[1]).toEqual({ type: "set_description", id: "t1", text: "abc!" });
    });
  });

  describe("a write by someone else that restores the text being sent while a save runs", () => {
    /**
     * "one two three" is saved with the line X added and the core has applied it and not answered;
     * no read of that change is taken. Someone else writes a changed line, which is shown, and then
     * writes the text being sent again: a read that shows the text of the save at a version that is
     * not the save's own.
     */
    async function restoredToSentText() {
      const core = await openEditing("one\ntwo\nthree", 150);
      const ack = gate();
      core.state.ackGates.set("set_description", ack.held);
      core.state.suppressEvents = true;
      await typeAtOnce("{Enter}X");
      blur();
      await expect.poll(() => described(core)).toHaveLength(1);
      await expect.poll(() => core.state.descriptions.get("t1")).toBe("one\ntwo\nthree\nX");
      core.state.suppressEvents = false;
      const reads = core.queriesOf("get_item").length;
      await core.changeDescription("t1", "one\nTWO\nthree");
      await readAfter(core, reads);
      expect(shownText()).toBe("one\ntwo\nthree\nX");
      await core.changeDescription("t1", "one\ntwo\nthree\nX");
      await settled();
      await frames();
      return { core, ack };
    }

    it("shows the restored text once the save is answered", async () => {
      const { core, ack } = await restoredToSentText();
      core.state.ackGates.delete("set_description");
      ack.release();
      await expect.poll(shownText).toBe("one\ntwo\nthree\nX");
      await settled();
      await frames();
      expect(shownText()).toBe("one\ntwo\nthree\nX");
    });

    it("does not save over the restored text without an edit", async () => {
      const { core, ack } = await restoredToSentText();
      core.state.ackGates.delete("set_description");
      ack.release();
      await expect.poll(shownText).toBe("one\ntwo\nthree\nX");
      await settled();
      await new Promise((resolve) => setTimeout(resolve, 600));
      await settled();
      expect(described(core)).toEqual([{ type: "set_description", id: "t1", text: "one\ntwo\nthree\nX" }]);
      expect(core.state.descriptions.get("t1")).toBe("one\ntwo\nthree\nX");
    });
  });

  describe("a change and then a write back to the baseline by someone else after the save's own change was read", () => {
    /**
     * "one two three" is saved with the line X added and the core has applied it; the read of that
     * change is taken. Someone else then writes a changed line, and then the text the save started
     * from, before the save is answered: the core ends up holding the text the saver started from.
     */
    async function changedAndWrittenBack(ownChangeRead: boolean) {
      const core = await openEditing("one\ntwo\nthree", 150);
      const ack = gate();
      core.state.ackGates.set("set_description", ack.held);
      core.state.suppressEvents = !ownChangeRead;
      const before = core.queriesOf("get_item").length;
      await typeAtOnce("{Enter}X");
      blur();
      await expect.poll(() => described(core)).toHaveLength(1);
      if (ownChangeRead) await expect.poll(() => core.queriesOf("get_item").length).toBeGreaterThan(before);
      else await expect.poll(() => core.state.descriptions.get("t1")).toBe("one\ntwo\nthree\nX");
      core.state.suppressEvents = false;
      await settled();
      await frames();
      for (const text of ["one\nTWO\nthree", "one\ntwo\nthree"]) {
        await otherWrites(core, text);
        expect(shownText()).toBe("one\ntwo\nthree\nX");
      }
      core.state.ackGates.delete("set_description");
      ack.release();
      return core;
    }

    it.each([
      ["was read", true],
      ["was not read", false],
    ])("ends with the editor and the core at the text written back, sent no more, when the save's own change %s", async (_name, ownChangeRead) => {
      const core = await changedAndWrittenBack(ownChangeRead);
      await settled();
      await pause(800);
      await settled();
      await frames();
      expect(shownText()).toBe("one\ntwo\nthree");
      expect(core.state.descriptions.get("t1")).toBe("one\ntwo\nthree");
      expect(sentTexts(core)).toEqual(["one\ntwo\nthree\nX"]);
    });
  });

  it("reads the item no more after a save whose own change was read while it ran", async () => {
    const core = await openEditing("abc");
    const ack = gate();
    core.state.ackGates.set("set_description", ack.held);
    await typeAtEnd("x");
    blur();
    await expect.poll(() => described(core)).toHaveLength(1);
    await expect.poll(() => core.queriesOf("get_item").length).toBeGreaterThan(1);
    await settled();
    await frames();
    const reads = core.queriesOf("get_item").length;
    core.state.ackGates.delete("set_description");
    ack.release();
    await settled();
    await frames();
    await settled();
    expect(core.queriesOf("get_item")).toHaveLength(reads);
    expect(shownText()).toBe("abcx");
  });

  describe("a change built on a save that is still running", () => {
    /** Starts a save of "a" plus the line X that the core has applied and not answered, with no read of its own change out. */
    async function saveRunning() {
      const core = await openEditing("a");
      const ack = gate();
      core.state.ackGates.set("set_description", ack.held);
      core.state.suppressEvents = true;
      await typeAtEnd("{Enter}X");
      blur();
      await expect.poll(() => described(core)).toHaveLength(1);
      await expect.poll(() => core.state.descriptions.get("t1")).toBe("a\nX");
      core.state.suppressEvents = false;
      const before = core.queriesOf("get_item").length;
      await core.changeDescription("t1", "a\nX\nY");
      await expect.poll(() => core.queriesOf("get_item").length).toBeGreaterThan(before);
      await settled();
      await frames();
      return {
        core,
        answer() {
          core.state.ackGates.delete("set_description");
          ack.release();
        },
      };
    }

    it("shows the sent text until the answer, and then what the core holds", async () => {
      const { core, answer } = await saveRunning();
      expect(shownText()).toBe("a\nX");
      answer();
      await expect.poll(shownText).toBe("a\nX\nY");
      await settled();
      expect(core.state.descriptions.get("t1")).toBe("a\nX\nY");
      expect(described(core)).toEqual([{ type: "set_description", id: "t1", text: "a\nX" }]);
    });

    it("keeps the text typed after the save was sent, and sends it whole over what was written meanwhile", async () => {
      const { core, answer } = await saveRunning();
      await focusEditor();
      await userEvent.keyboard("{Control>}{End}{/Control}!");
      expect(shownText()).toBe("a\nX!");
      blur();
      answer();
      await expect.poll(() => sentTexts(core)).toEqual(["a\nX", "a\nX!"]);
      await settled();
      await frames();
      expect(shownText()).toBe("a\nX!");
      expect(core.state.descriptions.get("t1")).toBe("a\nX!");
    });

    /** Another writer appends each of `lines` in turn, and the read of each is taken before the save is answered. */
    async function appendWhileRunning(core: Core, text: string, lines: string[]) {
      let current = text;
      for (const line of lines) {
        current = `${current}\n${line}`;
        const before = core.queriesOf("get_item").length;
        await core.changeDescription("t1", current);
        await expect.poll(() => core.queriesOf("get_item").length).toBeGreaterThan(before);
        await settled();
        await frames();
      }
      return current;
    }

    it.each([
      ["two", ["Z"], "a\nX\nY\nZ"],
      ["three", ["Z", "V"], "a\nX\nY\nZ\nV"],
    ])("takes over the core's text after the answer when %s reads were delivered during the save", async (_name, more, text) => {
      const { core, answer } = await saveRunning();
      await appendWhileRunning(core, "a\nX\nY", more);
      expect(shownText()).toBe("a\nX");
      answer();
      await expect.poll(shownText).toBe(text);
      await core.changeDescription("t1", `${text}\nW`);
      await expect.poll(shownText).toBe(`${text}\nW`);
      await settled();
      await frames();
      expect(core.state.descriptions.get("t1")).toBe(`${text}\nW`);
      expect(described(core)).toEqual([{ type: "set_description", id: "t1", text: "a\nX" }]);
    });

    it("sends nothing after the answer when several reads were taken during the save", async () => {
      const { core, answer } = await saveRunning();
      await appendWhileRunning(core, "a\nX\nY", ["Z", "V"]);
      answer();
      await settled();
      await frames();
      await focusEditor();
      blur();
      await settled();
      expect(described(core)).toHaveLength(1);
      expect(core.state.descriptions.get("t1")).toBe("a\nX\nY\nZ\nV");
    });
  });

  describe("a change built on a save whose own change was read first", () => {
    /** Starts a save of "a" plus the line X, and takes the read that its own change raised, before the save is answered. */
    async function saveRunningAfterOwnRead() {
      const core = await openEditing("a");
      const ack = gate();
      core.state.ackGates.set("set_description", ack.held);
      const before = core.queriesOf("get_item").length;
      await typeAtEnd("{Enter}X");
      blur();
      await expect.poll(() => described(core)).toHaveLength(1);
      await expect.poll(() => core.queriesOf("get_item").length).toBeGreaterThan(before);
      await settled();
      await frames();
      expect(core.state.descriptions.get("t1")).toBe("a\nX");
      return {
        core,
        answer() {
          core.state.ackGates.delete("set_description");
          ack.release();
        },
      };
    }

    async function append(core: Core, lines: string[]) {
      let current = core.state.descriptions.get("t1") ?? "";
      for (const line of lines) {
        current = `${current}\n${line}`;
        const before = core.queriesOf("get_item").length;
        await core.changeDescription("t1", current);
        await expect.poll(() => core.queriesOf("get_item").length).toBeGreaterThan(before);
        await settled();
        await frames();
      }
      return current;
    }

    it.each([
      ["one", ["Y"]],
      ["two", ["Y", "Z"]],
      ["three", ["Y", "Z", "V"]],
    ])("takes over the core's text after the answer when its own change and %s more were read before it", async (_name, lines) => {
      const { core, answer } = await saveRunningAfterOwnRead();
      const text = await append(core, lines);
      expect(shownText()).toBe("a\nX");
      answer();
      await expect.poll(shownText).toBe(text);
      await core.changeDescription("t1", `${text}\nW`);
      await expect.poll(shownText).toBe(`${text}\nW`);
      await settled();
      await frames();
      expect(core.state.descriptions.get("t1")).toBe(`${text}\nW`);
      expect(described(core)).toEqual([{ type: "set_description", id: "t1", text: "a\nX" }]);
    });
  });

  describe("a save that fails after reads of the core were taken", () => {
    /** Starts a save of "a" plus the line X that the core will refuse, held before it is answered. */
    async function refusedSave() {
      const core = await openEditing("a");
      const applied = gate();
      core.state.commandGates.set("set_description", applied.held);
      core.state.refuseNext.set("set_description", { kind: "storage", message: "storage: disk is full" });
      await typeAtEnd("{Enter}X");
      blur();
      await expect.poll(() => described(core)).toHaveLength(1);
      return {
        core,
        async fail() {
          core.state.commandGates.delete("set_description");
          applied.release();
          await expect.element(page.getByText("storage: disk is full")).toBeVisible();
          await settled();
          await frames();
        },
      };
    }

    it("keeps the typed text over changes by others, and the retry sends it whole", async () => {
      const { core, fail } = await refusedSave();
      for (const text of ["a\nY", "a\nY\nZ"]) await otherWrites(core, text);
      expect(shownText()).toBe("a\nX");
      await fail();
      await otherWrites(core, "a\nY\nZ\nV");
      expect(shownText()).toBe("a\nX");
      expect(core.state.descriptions.get("t1")).toBe("a\nY\nZ\nV");
      await page.getByRole("button", { name: "Try again" }).click();
      await expect.poll(() => sentTexts(core)).toEqual(["a\nX", "a\nX"]);
      await settled();
      await frames();
      expect(shownText()).toBe("a\nX");
      expect(core.state.descriptions.get("t1")).toBe("a\nX");
    });

    it("takes over what was written during the save once the typing is taken back", async () => {
      const { core, fail } = await refusedSave();
      await otherWrites(core, "remote");
      await fail();
      await focusEditor();
      await userEvent.keyboard("{Control>}{End}{/Control}{Backspace}{Backspace}");
      expect(shownText()).toBe("a");
      blur();
      await expect.poll(shownText).toBe("remote");
      await settled();
      expect(described(core)).toHaveLength(1);
    });

    it("takes the core's text over at once when the typing was taken back before the save failed", async () => {
      const core = await openEditing("abc");
      await focusEditor();
      await otherWrites(core, "remote");
      const applied = gate();
      core.state.commandGates.set("set_description", applied.held);
      core.state.refuseNext.set("set_description", { kind: "storage", message: "storage: disk is full" });
      await typeAtEnd("x");
      blur();
      await expect.poll(() => described(core)).toHaveLength(1);
      await typeAtEnd("{Backspace}");
      blur();
      expect(shownText()).toBe("abc");
      core.state.commandGates.delete("set_description");
      applied.release();
      await expect.poll(shownText).toBe("remote");
      await settled();
      expect(described(core)).toHaveLength(1);
    });
  });
});

describe("an editor that is not being edited", () => {
  it("takes the core's text over and sends the saved text no second time", async () => {
    const core = await openEditing("abc", 150);
    const ack = gate();
    core.state.ackGates.set("set_description", ack.held);
    const before = core.queriesOf("get_item").length;
    await typeAtEnd("x");
    blur();
    await expect.poll(() => described(core)).toHaveLength(1);
    await readAfter(core, before);
    await otherWrites(core, "remote");
    core.state.ackGates.delete("set_description");
    ack.release();
    await expect.poll(shownText).toBe("remote");
    await pause(500);
    await settled();
    expect(sentTexts(core)).toEqual(["abcx"]);
    expect(core.state.descriptions.get("t1")).toBe("remote");
    expect(shownText()).toBe("remote");
  });

  /** Replaces the whole text of the editor with `text` and leaves it. */
  async function replaceAll(text: string) {
    await focusEditor();
    holdTimers();
    await userEvent.keyboard("{Control>}a{/Control}");
    await userEvent.keyboard(text.replaceAll("\n", "{Enter}"));
    vi.useRealTimers();
    blur();
  }

  it.each([
    ["a", "a\nX", ["a\nY"]],
    ["Title\nBody", "Heading\nBody", ["Title\nBody more", "Body"]],
    ["one two\ntext", "one two more", ["text"]],
    ["one\ntwo\nthree", "three", ["one\nnew\ntwo\nthree"]],
  ])("ends at the core's text: %j saved as %j, then written as %j", async (text, saved, others) => {
    const core = await openEditing(text, 150);
    const ack = gate();
    core.state.ackGates.set("set_description", ack.held);
    await replaceAll(saved);
    await expect.poll(() => core.state.descriptions.get("t1")).toBe(saved);
    for (const other of others) await otherWrites(core, other);
    core.state.ackGates.delete("set_description");
    ack.release();
    const end = others.at(-1)!;
    await expect.poll(shownText).toBe(end);
    await pause(500);
    await settled();
    expect(shownText()).toBe(end);
    expect(core.state.descriptions.get("t1")).toBe(end);
    expect(sentTexts(core)).toEqual([saved]);
  });

  it("doubles no line when the save's text is built on only after the answer", async () => {
    const core = await openEditing("b0", 150);
    const applied = gate();
    const ack = gate();
    core.state.commandGates.set("set_description", applied.held);
    core.state.ackGates.set("set_description", ack.held);
    await replaceAll("s2\ns1");
    await expect.poll(() => described(core)).toHaveLength(1);
    await otherWrites(core, "r1");
    core.state.suppressEvents = true;
    core.state.commandGates.delete("set_description");
    applied.release();
    await expect.poll(() => core.state.descriptions.get("t1")).toBe("s2\ns1");
    await core.changeDescription("t1", "s2\ns1\nq");
    core.state.ackGates.delete("set_description");
    ack.release();
    await expect.poll(shownText).toBe("s2\ns1\nq");
    await pause(500);
    await settled();
    expect(shownText()).toBe("s2\ns1\nq");
    expect(core.state.descriptions.get("t1")).toBe("s2\ns1\nq");
    expect(sentTexts(core)).toEqual(["s2\ns1"]);
  });

  it("keeps the sent text while the save runs, and overwrites a write that lands before its commit", async () => {
    const core = await openEditing("abc", 150);
    const applied = gate();
    core.state.commandGates.set("set_description", applied.held);
    await typeAtEnd("x");
    blur();
    await expect.poll(() => described(core)).toHaveLength(1);
    await otherWrites(core, "remote");
    expect(shownText()).toBe("abcx");
    core.state.commandGates.delete("set_description");
    applied.release();
    await expect.poll(() => core.state.descriptions.get("t1")).toBe("abcx");
    await pause(500);
    await settled();
    expect(shownText()).toBe("abcx");
    expect(sentTexts(core)).toEqual(["abcx"]);
  });

  it("sends nothing more when the panel is closed while a save is out", async () => {
    const core = await openEditing("abc", 150);
    const ack = gate();
    core.state.ackGates.set("set_description", ack.held);
    await typeAtEnd("x");
    await expect.poll(() => described(core)).toHaveLength(1);
    await page.getByRole("button", { name: "Close" }).click();
    await expect.element(page.getByRole("textbox", { name: "Title" })).not.toBeInTheDocument();
    await core.changeDescription("t1", "remote");
    core.state.ackGates.delete("set_description");
    ack.release();
    await pause(500);
    await settled();
    expect(sentTexts(core)).toEqual(["abcx"]);
    expect(core.state.descriptions.get("t1")).toBe("remote");
  });
});

describe("a save while a read of the core is out", () => {
  const READ_FAILURE = "The index is busy.";
  const CHANGED = [{ type: "item", id: "t1" }] as const;

  /** Holds every `get_item` answer, the panel's own refresh included, until `release` is called. */
  function holdReads(core: Core) {
    const held = gate();
    core.state.lateGates.set("get_item", held.held);
    return {
      release() {
        core.state.lateGates.delete("get_item");
        held.release();
      },
    };
  }

  /** Waits until `core-changed` has made the saver read the item again, after `before` reads. */
  async function readAsked(core: Core, before: number) {
    await expect.poll(() => core.queriesOf("get_item").length).toBeGreaterThan(before);
    await frames();
  }

  /** Makes every `get_item` read that starts after `start()` fail once `release()` is called, until `stop()`. */
  function failingReads() {
    const original = commands.coreQuery;
    let hold: Promise<void> | null = null;
    vi.spyOn(commands, "coreQuery").mockImplementation(async (workspace, question, options) => {
      const waiting = hold;
      if (!waiting || question.type !== "get_item") return original(workspace, question, options);
      await waiting;
      return { status: "error", error: { kind: "storage", message: READ_FAILURE } };
    });
    const held = gate();
    return {
      start() {
        hold = held.held;
      },
      release: held.release,
      stop() {
        hold = null;
      },
    };
  }

  const retryDescription = () =>
    Array.from(
      document.querySelectorAll<HTMLElement>('[data-slot="item-detail-description"] button'),
      (button) => button,
    ).find((button) => button.textContent === "Try again");

  async function typeBAtEnd() {
    await focusEditor();
    await userEvent.keyboard("{Control>}{End}{/Control}{Backspace}B");
  }

  it("waits for the read of a change that is still out, and sends the editor's text", async () => {
    const core = await openEditing("a\nb");
    const reads = holdReads(core);
    const before = core.queriesOf("get_item").length;
    await core.changeDescription("t1", "A\nb");
    await readAsked(core, before);
    await typeBAtEnd();
    expect(shownText()).toBe("a\nB");
    blur();
    await settled();
    expect(described(core)).toEqual([]);
    reads.release();
    await expect.poll(() => sentTexts(core)).toEqual(["a\nB"]);
    await settled();
    await frames();
    expect(shownText()).toBe("a\nB");
    expect(core.state.descriptions.get("t1")).toBe("a\nB");
  });

  it("holds the save of a typing pause as well as the one of a blur", async () => {
    const core = await openEditing("a\nb", 100);
    const reads = holdReads(core);
    const before = core.queriesOf("get_item").length;
    await core.changeDescription("t1", "A\nb");
    await readAsked(core, before);
    await typeBAtEnd();
    await pause(300);
    await settled();
    expect(described(core)).toEqual([]);
    reads.release();
    await expect.poll(() => sentTexts(core)).toEqual(["a\nB"]);
    expect(shownText()).toBe("a\nB");
  });

  it("holds the second save of a queue until the read that follows the first one has been taken", async () => {
    const core = await openEditing("Start");
    const ack = gate();
    core.state.ackGates.set("set_description", ack.held);
    const reads = holdReads(core);
    await typeAtEnd("1");
    blur();
    await expect.poll(() => described(core)).toHaveLength(1);
    // The save changed the core, so a read of it is out; the answer to the save is not given yet.
    await expect.poll(() => core.queriesOf("get_item").length).toBeGreaterThan(2);
    await focusEditor();
    await userEvent.keyboard("2");
    blur();
    core.state.ackGates.delete("set_description");
    ack.release();
    await settled();
    await frames();
    expect(described(core)).toHaveLength(1);
    reads.release();
    await expect.poll(() => described(core)).toHaveLength(2);
    expect(described(core).map((command) => (command as { text: string }).text)).toEqual(["Start1", "Start12"]);
  });

  it("sends the editor's text in the second save of a queue over a change made while the first ran", async () => {
    const core = await openEditing("a\nb\nc");
    const ack = gate();
    core.state.ackGates.set("set_description", ack.held);
    const reads = holdReads(core);
    await typeAtEnd("x");
    blur();
    await expect.poll(() => described(core)).toHaveLength(1);
    const before = core.queriesOf("get_item").length;
    // Someone else changes the first line on top of the text of the save, while the save runs.
    await core.changeDescription("t1", "A\nb\ncx");
    await readAsked(core, before);
    await typeAtEnd("y");
    blur();
    core.state.ackGates.delete("set_description");
    ack.release();
    await settled();
    expect(described(core)).toHaveLength(1);
    reads.release();
    await expect.poll(() => sentTexts(core)).toEqual(["a\nb\ncx", "a\nb\ncxy"]);
    await settled();
    await frames();
    expect(shownText()).toBe("a\nb\ncxy");
  });

  it("sends the text when the read shows what the saver already believes", async () => {
    const core = await openEditing("abc");
    const reads = holdReads(core);
    const before = core.queriesOf("get_item").length;
    await core.emitChange([...CHANGED]);
    await readAsked(core, before);
    await typeAtEnd("x");
    blur();
    await settled();
    expect(described(core)).toEqual([]);
    reads.release();
    await expect.poll(() => described(core)).toHaveLength(1);
    expect(described(core)).toEqual([{ type: "set_description", id: "t1", text: "abcx" }]);
  });

  it("sends the editor's text after the panel closed while the read was out", async () => {
    const core = await openEditing("a\nb");
    const reads = holdReads(core);
    const before = core.queriesOf("get_item").length;
    await core.changeDescription("t1", "A\nb");
    await readAsked(core, before);
    await typeBAtEnd();
    await page.getByRole("button", { name: "Close" }).click();
    await expect.element(page.getByRole("textbox", { name: "Title" })).not.toBeInTheDocument();
    await settled();
    expect(described(core)).toEqual([]);
    reads.release();
    await expect.poll(() => described(core)).toHaveLength(1);
    expect(described(core)).toEqual([{ type: "set_description", id: "t1", text: "a\nB" }]);
  });

  it("offers the text and sends nothing when the read is answered after the workspace was switched", async () => {
    const add = vi.spyOn(toastManager, "add");
    const core = await openEditing("a\nb");
    const reads = holdReads(core);
    const before = core.queriesOf("get_item").length;
    await core.changeDescription("t1", "A\nb");
    await readAsked(core, before);
    await typeBAtEnd();
    blur();
    await settled();
    await openWorkspace("w2");
    expect(add).not.toHaveBeenCalled();
    reads.release();
    await expect
      .poll(() => add.mock.calls.map(([options]) => options.description))
      .toContain("The workspace was switched before it was sent.");
    await settled();
    expect(described(core)).toEqual([]);
  });

  it("keeps the text, shows the failure and sends nothing when the read fails, and the retry reads again first", async () => {
    const core = await openEditing("a\nb");
    const failing = failingReads();
    failing.start();
    await core.changeDescription("t1", "A\nb");
    await frames();
    await typeBAtEnd();
    blur();
    failing.release();
    await expect.element(page.getByText(`The description could not be read before it was saved: ${READ_FAILURE}`)).toBeVisible();
    expect(shownText()).toBe("a\nB");
    expect(described(core)).toEqual([]);
    await expect.poll(() => editorElement()?.getAttribute("aria-invalid")).toBe("true");

    // Nothing is sent by itself, and a blur does not send against the old text.
    await focusEditor();
    blur();
    await settled();
    expect(described(core)).toEqual([]);

    failing.stop();
    const before = core.queriesOf("get_item").length;
    retryDescription()?.click();
    await expect.poll(() => described(core)).toHaveLength(1);
    expect(core.queriesOf("get_item").length).toBeGreaterThan(before);
    expect(described(core)).toEqual([{ type: "set_description", id: "t1", text: "a\nB" }]);
    await expect.element(page.getByText(READ_FAILURE)).not.toBeInTheDocument();
    expect(shownText()).toBe("a\nB");
  });

  it("reads again before it sends the text that was typed after the read failed", async () => {
    const core = await openEditing("a\nb");
    const failing = failingReads();
    failing.start();
    await core.changeDescription("t1", "A\nb");
    await frames();
    await typeBAtEnd();
    blur();
    failing.release();
    await expect.element(page.getByText(`The description could not be read before it was saved: ${READ_FAILURE}`)).toBeVisible();
    failing.stop();
    await focusEditor();
    await userEvent.keyboard("!");
    blur();
    await expect.poll(() => described(core)).toHaveLength(1);
    expect(described(core)).toEqual([{ type: "set_description", id: "t1", text: "a\nB!" }]);
  });

  it("reads again before it sends text typed after a read failed that no save waited for", async () => {
    const core = await openEditing("a\nb");
    const failing = failingReads();
    failing.start();
    await core.changeDescription("t1", "A\nb");
    await frames();
    failing.release();
    await settled();
    await frames();
    failing.stop();
    expect(shownText()).toBe("a\nb");
    await typeAtEnd("!");
    blur();
    await expect.poll(() => described(core)).toHaveLength(1);
    expect(described(core)).toEqual([{ type: "set_description", id: "t1", text: "a\nb!" }]);
    await settled();
    await frames();
    expect(shownText()).toBe("a\nb!");
    expect(core.state.descriptions.get("t1")).toBe("a\nb!");
  });

  it("offers the text in a toast and sends nothing when the read finds no item", async () => {
    const add = vi.spyOn(toastManager, "add");
    const core = await openEditing("a\nb");
    const reads = holdReads(core);
    const before = core.queriesOf("get_item").length;
    core.state.items.splice(
      core.state.items.findIndex((item) => item.id === "t1"),
      1,
    );
    await core.emitChange([...CHANGED]);
    await readAsked(core, before);
    await typeBAtEnd();
    blur();
    await settled();
    expect(described(core)).toEqual([]);
    reads.release();
    // The panel loses the item as well, so the section is gone: the failure is offered in a toast.
    await expect
      .poll(() => add.mock.calls.map(([options]) => options.description))
      .toContain("The description could not be read before it was saved: The item was not found.");
    await settled();
    expect(described(core)).toEqual([]);
  });

  it("offers the text in a toast when the read fails after the section went away", async () => {
    const add = vi.spyOn(toastManager, "add");
    const core = await openEditing("a\nb");
    const failing = failingReads();
    failing.start();
    await core.changeDescription("t1", "A\nb");
    await frames();
    await typeBAtEnd();
    await page.getByRole("button", { name: "Close" }).click();
    await expect.element(page.getByRole("textbox", { name: "Title" })).not.toBeInTheDocument();
    failing.release();
    await expect
      .poll(() => add.mock.calls.map(([options]) => options.description))
      .toContain(`The description could not be read before it was saved: ${READ_FAILURE}`);
    await settled();
    expect(described(core)).toEqual([]);
  });
});

describe("the editor", () => {
  it("works under React StrictMode: one command per change, nothing for an untouched text", async () => {
    const core = seed();
    core.state.descriptions.set("t1", "Text");
    await open({ delay: NEVER, strict: true });
    await expect.element(rendered()).toBeVisible();
    expect(document.querySelectorAll('[aria-label="Description"][role="textbox"]')).toHaveLength(1);
    await focusEditor();
    blur();
    await settled();
    expect(described(core)).toEqual([]);
    await typeAtEnd("!");
    blur();
    await expect.poll(() => described(core)).toHaveLength(1);
    expect(described(core)).toEqual([{ type: "set_description", id: "t1", text: "Text!" }]);
  });

  it("takes its colours from the theme, so the dark theme restyles it without a remount", async () => {
    await openEditing("Some text");
    const element = editorElement() as HTMLElement;
    const light = getComputedStyle(element).color;
    document.documentElement.classList.add("dark");
    try {
      expect(editorElement()).toBe(element);
      expect(getComputedStyle(element).color).not.toBe(light);
    } finally {
      document.documentElement.classList.remove("dark");
    }
  });
});

describe("what the description may contain", () => {
  const view = () => renderedElement() as HTMLElement;
  const links = () => Array.from(view().querySelectorAll<HTMLElement>("a"));
  const pwned = () => (window as unknown as { __pwned?: number }).__pwned;

  it.each([
    ["a script", "<script>window.__pwned = 1</script>"],
    ["an image with a handler", '<img src="x" onerror="window.__pwned = 1">'],
    ["a tag inside a sentence", 'see <img src="x" onerror="window.__pwned = 1"> here'],
    ["an HTML link", '<a href="javascript:window.__pwned = 1">link</a>'],
    ["an unclosed tag", "<div><script>window.__pwned = 1"],
    ["nested tags", '<svg><style><img src="x" onerror="window.__pwned = 1"></style></svg>'],
    ["a comment", "<!-- <img src=x onerror=window.__pwned=1> -->"],
    ["a tag in a heading", "# <iframe src=x></iframe>"],
    ["a tag in a table", "| <img src=x onerror=window.__pwned=1> |\n|---|\n| <b>x</b> |"],
    ["a tag in a list", "- <object data=x></object>"],
  ])("shows %s as text and creates nothing from it", async (_name, source) => {
    const core = await openEditing(source);
    const written = source.replace(/^# |^- |\|---\||\| | \||\n/g, "");
    expect(view().textContent).toBe(written);
    expect(view().querySelector("script, img, iframe, object, embed, style, svg, b, div[onerror], a")).toBeNull();
    expect(view().querySelector("[onerror], [onclick]")).toBeNull();
    await settled();
    expect(pwned()).toBeUndefined();
    expect(described(core)).toEqual([]);
  });

  it("shows HTML written as entities as the characters, not as elements", async () => {
    await openEditing("&lt;script&gt;x&lt;/script&gt; &copy; &#38; `&copy;`");
    expect(view().textContent).toBe("<script>x</script> © & &copy;");
    expect(view().querySelector("script")).toBeNull();
  });

  it.each([
    ["a javascript: link", "[run](javascript:window.__pwned=1)", "run (javascript:window.__pwned=1)"],
    ["a javascript: link with an entity", "[run](&#106;avascript:alert)", "run (javascript:alert)"],
    ["a data: link", "[page](data:text/html,x)", "page (data:text/html,x)"],
    ["a file: link", "[file](file:///C:/x.exe)", "file (file:///C:/x.exe)"],
    ["an upper-case scheme", "[a](HTTPS://example.com)", "a (HTTPS://example.com)"],
    ["a relative link", "[doc](./notes.md)", "doc (./notes.md)"],
    ["an address with a space", "[a](<https://example.com/a b>)", "a (https://example.com/a b)"],
    ["a space written as an entity", "[a](https://example.com/&#32;b)", "a (https://example.com/ b)"],
    ["a reference-style javascript: link", "[run][r]\n\n[r]: javascript:alert(1)", "run (javascript:alert(1))"],
    ["an autolinked mail address", "a@example.com", "a@example.com"],
    ["a javascript: autolink", "<javascript:alert(1)>", "javascript:alert(1)"],
    ["a data: image", "![chart](data:image/png;base64,AAAA)", "chart"],
  ])("writes %s out as text and does not offer it", async (_name, source, written) => {
    await openEditing(source);
    expect(view().textContent).toBe(written);
    expect(links()).toEqual([]);
    expect(view().querySelector("img")).toBeNull();
  });

  it.each([
    ["a link", "[the docs](https://example.com/docs)", "the docs", "https://example.com/docs"],
    ["an autolink", "https://example.com/bare", "https://example.com/bare", "https://example.com/bare"],
    ["a www address", "www.example.com", "www.example.com", "http://www.example.com"],
    ["a reference-style link", "[docs][d]\n\n[d]: http://example.com/r", "docs", "http://example.com/r"],
    ["an entity in the address", "[a](https://example.com/?x=1&amp;y=2)", "a", "https://example.com/?x=1&y=2"],
    ["an image, as a link to it", "![chart](https://example.com/c.png)", "chart", "https://example.com/c.png"],
    ["an image inside a link", "[![badge](https://example.com/b.png)](https://example.com/to)", "badge", "https://example.com/to"],
  ])("opens %s in the system browser, by click and by Enter", async (_name, source, words, href) => {
    const core = await openEditing(source);
    expect(links().map((link) => [link.textContent, link.title, link.getAttribute("href")])).toEqual([
      [words, href, null],
    ]);
    expect(view().querySelector("img")).toBeNull();
    await userEvent.click(links()[0]!);
    await expect.poll(() => vi.mocked(openUrl).mock.calls).toEqual([[href]]);
    links()[0]!.focus();
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => vi.mocked(openUrl).mock.calls).toEqual([[href], [href]]);
    // A link is followed, not edited.
    expect(editorShown()).toBe(false);
    await settled();
    expect(described(core)).toEqual([]);
  });

  const inner = "https://inner.example";
  const outer = "https://outer.example";

  it.each([
    ["among words", `[see <${inner}> now](${outer})`],
    ["as all of the words", `[<${inner}>](${outer})`],
    ["inside emphasis", `[*see **<${inner}>***](${outer})`],
    ["in a heading", `# [see <${inner}>](${outer})`],
    ["in a list", `- [see <${inner}>](${outer})`],
    ["in a table", `| [see <${inner}>](${outer}) |\n|---|`],
    ["as a reference", `[see <${inner}>][r]\n\n[r]: ${outer}`],
  ])("opens one address, and not the editor, for a link with another %s", async (_name, source) => {
    await openEditing(source);
    expect(links()).toHaveLength(1);
    const drawnInner = Array.from(links()[0]!.querySelectorAll<HTMLElement>("*"))
      .filter((node) => node.textContent === inner)
      .at(-1)!;
    await userEvent.click(drawnInner);
    await frames();
    expect(vi.mocked(openUrl).mock.calls).toEqual([[outer]]);
    links()[0]!.focus();
    await userEvent.keyboard("{Enter}");
    await frames();
    expect(vi.mocked(openUrl).mock.calls).toEqual([[outer], [outer]]);
    expect(editorShown()).toBe(false);
  });

  it("opens nothing more while Enter is held down on a link", async () => {
    await openEditing("[a](https://example.com)");
    links()[0]!.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", repeat: true, bubbles: true }));
    await frames();
    expect(vi.mocked(openUrl)).not.toHaveBeenCalled();
    expect(editorShown()).toBe(false);
  });

  it.each([
    ["their own address", "<https://example.com/a?b=1>", "https://example.com/a?b=1"],
    ["their own address with the slash of an empty path", "https://example.com/", "https://example.com/"],
    ["their address without its scheme", "[example.com/a](https://example.com/a)", "example.com/a"],
    ["their host name", "[example.com](https://example.com)", "example.com"],
    ["a www address", "www.example.com", "www.example.com"],
    ["an IPv6 address", "<http://[::1]:8080/x>", "http://[::1]:8080/x"],
    ["their host name and a direction override", "[example.com\u202E](https://example.com)", "example.com"],
    ["their own address around a direction override", "<https://a.example/\u202Emoc>", "https://a.example/moc"],
  ])("writes nothing after a link whose words are %s", async (_name, source, written) => {
    await openEditing(source);
    expect(view().textContent).toBe(written);
    expect(links()).toHaveLength(1);
  });

  const evil = "https://evil.example/x";

  it.each([
    ["ordinary words", "[the docs](https://evil.example/x)", `the docs (${evil})`],
    ["split by a zero width space", `[paypal\u200B.com](${evil})`, `paypal\u200B.com (${evil})`],
    ["split by a soft hyphen", `[paypal\u00AD.com](${evil})`, `paypal\u00AD.com (${evil})`],
    ["split after the dot", `[paypal.\u200Bcom](${evil})`, `paypal.\u200Bcom (${evil})`],
    ["written with a one dot leader", `[paypal\u2024com](${evil})`, `paypal\u2024com (${evil})`],
    ["an IPv4 address", `[192.168.0.1](${evil})`, `192.168.0.1 (${evil})`],
    ["an IPv6 address", `[2001:db8::1](${evil})`, `2001:db8::1 (${evil})`],
    ["of mixed scripts", `[\u0440\u0430ypal.com](${evil})`, `\u0440\u0430ypal.com (${evil})`],
    ["its host with a trailing dot", "[example.com.](https://example.com)", "example.com. (https://example.com)"],
    ["its host in other letters", "[Example.com](https://example.com)", "Example.com (https://example.com)"],
    ["its host without the port", "[example.com](https://example.com:8443)", "example.com (https://example.com:8443)"],
    ["empty", `[](${evil})`, ` (${evil})`],
    ["an image without a name", `![](${evil})`, `Image (${evil})`],
    ["another address", "[https://bank.example](https://evil.example/x)", "https://bank.example (https://evil.example/x)"],
    [
      "an address of mixed scripts",
      "<https://\u0440\u0430ypal.com>",
      "https://\u0440\u0430ypal.com (https://xn--ypal-43d9g.com)",
    ],
    [
      "an address with a user name",
      "<https://bank.example@evil.example>",
      "https://bank.example@evil.example (https://evil.example)",
    ],
    [
      "an IPv6 address written long",
      "<http://[2001:DB8:0:0::1]/x>",
      "http://[2001:DB8:0:0::1]/x (http://[2001:db8::1]/x)",
    ],
    ["a host name", "[bank.example](https://evil.example)", "bank.example (https://evil.example)"],
    ["the same host over another scheme", "[https://a.example](http://a.example)", "https://a.example (http://a.example)"],
    ["an image named like an address", "![bank.example](https://evil.example)", "bank.example (https://evil.example)"],
    ["formatted words", "[**bank**.example](https://evil.example)", "bank.example (https://evil.example)"],
  ])("writes the destination after a link whose words are %s", async (_name, source, written) => {
    await openEditing(source);
    expect(view().textContent).toBe(written);
    expect(links()).toHaveLength(1);
    expect(written.endsWith(`(${links()[0]!.title})`)).toBe(true);
  });

  const pair = `Our bank (${evil})`;
  const bank = `[Our bank](${evil})`;

  it.each([
    [
      "an override after an isolate that ends early, in the words",
      `[Our bank\u2069\u202E](${evil}) (elpmaxe.knab//:sptth) `,
      [`${pair} (elpmaxe.knab//:sptth)`],
    ],
    ["an override before the link", `\u202E${bank} after`, [`${pair} after`]],
    ["an override after the link", `${bank}\u202E (after)`, [`${pair} (after)`]],
    ["an embedding and a mark around it", `\u202Bsee\u200F ${bank} \u061Cnow`, [`see ${pair} now`]],
    ["isolates and a paragraph separator", `\u2067${bank}\u2029\u202E(after)`, [`${pair} (after)`]],
    ["controls written as references", `&#x202E;see ${bank} &rlm;now`, [`see ${pair} now`]],
    ["an override in a list item", `- \u202E${bank} after`, [`${pair} after`]],
    ["an override in a table cell", `| \u202E${bank} after |\n|---|`, [`${pair} after`]],
    ["an override in a heading", `# \u202E**${bank}** after`, [`${pair} after`]],
    ["an override in code beside the link", `\`\u202Ecode\` ${bank}`, [`code ${pair}`]],
    ["an override in the paragraph above", `\u202Eabove\n\n${bank}`, ["above", pair]],
    [
      "right-to-left punctuation around it",
      `\u05BE ${bank} \u05BE (bank.example)`,
      [`\u05BE ${pair} \u05BE (bank.example)`],
    ],
    [
      "right-to-left letters around it",
      `\u05D0\u05D1 ${bank} \u05D2\u05D3 (bank.example)`,
      [`\u05D3\u05D2 ${pair} \u05D1\u05D0 (bank.example)`],
    ],
    ["right-to-left letters in a list item", `- \u05D0 ${bank} \u05D0 (bank.example)`, [`\u05D0 ${pair} \u05D0 (bank.example)`]],
    ["right-to-left letters in a table cell", `| \u05D0 ${bank} \u05D0 (bank.example) |\n|---|`, [`\u05D0 ${pair} \u05D0 (bank.example)`]],
    [
      "a right-to-left link to another address before it",
      `[\u05D0](https://bank.example) ${bank}`,
      [`\u05D0 (https://bank.example) ${pair}`],
    ],
  ])("draws the destination right after the words of a link with %s", async (_name, source, lines) => {
    await openEditing(source);
    expect(drawnLines(view())).toEqual(lines);
    expect(view().textContent).not.toMatch(/\p{Bidi_Control}|[\u2028\u2029]/u);
  });

  const details = "https://example.com/a";
  const reversed = (text: string) => Array.from(text).reverse().join("");
  const read = reversed("\u05E7\u05E8\u05D0");
  const here = reversed("\u05DB\u05D0\u05DF");
  const more = reversed("\u05E4\u05E8\u05D8\u05D9\u05DD");

  // Read from the right: the words, the link with its address after it, the words.
  it.each([
    [
      "a link with words of its own direction",
      `\u05E7\u05E8\u05D0 [\u05E4\u05E8\u05D8\u05D9\u05DD](${details}) \u05DB\u05D0\u05DF`,
      `${here} ${more} (${details}) ${read}`,
    ],
    [
      "a link with left-to-right words",
      `\u05E7\u05E8\u05D0 [GitHub](${details}) \u05DB\u05D0\u05DF`,
      `${here} GitHub (${details}) ${read}`,
    ],
    [
      "a link after left-to-right words",
      `Keel [\u05E4\u05E8\u05D8\u05D9\u05DD](${details})`,
      `Keel ${more} (${details})`,
    ],
  ])("draws a right-to-left paragraph with %s in its reading order", async (_name, source, line) => {
    await openEditing(source);
    expect(drawnLines(view())).toEqual([line]);
    expect(links()).toHaveLength(1);
  });

  const yod = "\u05D9";
  const word = "\u05D0\u05D1";
  const drawnWord = reversed(word);
  // A link whose words name another address, and what has to be drawn of it in one piece.
  const named = `[Our bank (https://bank.example)](${evil})`;
  const namedPiece = `Our bank (https://bank.example) (${evil})`;
  // Latin-looking letters that are read from left to right without being Latin letters.
  const enclosed = "\u24D1\u24D0\u24DD\u24DA.\u24D4\u24E7";
  const numerals = "\u217C\u2170\u217E\u217C.\u217D\u217C";
  // The words of a link and the address after them share an element.
  const piece = (index = 0) => links()[index]!.parentElement!;

  it.each([
    ["a right-to-left letter before the link", `${yod} ${named}`, [namedPiece]],
    ["a right-to-left letter after the link", `${named} ${yod}`, [namedPiece]],
    ["a right-to-left letter on both sides", `${yod} ${named} ${yod}`, [namedPiece]],
    ["a right-to-left letter before it in a list item", `- ${yod} ${named}`, [namedPiece]],
    ["a right-to-left letter before it in a heading", `# ${yod} ${named}`, [namedPiece]],
    ["a right-to-left letter before it in a table cell", `| ${yod} ${named} |\n|---|`, [namedPiece]],
    ["an address in enclosed letters after it", `${bank} ${yod} (${enclosed})`, [pair]],
    ["an address in Roman numeral letters after it", `${bank} ${yod} (${numerals})`, [pair]],
    ["an address in the next table cell", `| ${yod} ${bank} | (https://bank.example) |\n|---|---|`, [pair]],
    ["letters like an address in the next table cell", `| ${yod} ${bank} | ${enclosed} |\n|---|---|`, [pair]],
    ["right-to-left words before another address", `[${word}](${evil}) (https://bank.example)`, [`${drawnWord} (${evil})`]],
    ["right-to-left words among left-to-right ones", `Keel [${word}](${evil}) now`, [`${drawnWord} (${evil})`]],
    ["left-to-right words among right-to-left ones", `${word} ${bank} ${word}`, [pair]],
    ["right-to-left words among right-to-left ones", `${yod} [${word}](${evil}) ${yod}`, [`${drawnWord} (${evil})`]],
    [
      "a second link in the block",
      `${yod} ${bank} ${yod} [${word}](${details}) ${yod}`,
      [pair, `${drawnWord} (${details})`],
    ],
    ["a line break in its words", `${yod} [Our  \nbank](${evil}) ${yod}`, [pair]],
  ])("draws the address right after the words of a link with %s", async (_name, source, pieces) => {
    await openEditing(source);
    expect(pieces.map((_piece, index) => drawnAcross(view(), piece(index)))).toEqual(pieces.map(withoutSpaces));
  });

  it("draws an address that is written out as text right after the words of its link", async () => {
    await openEditing(`${yod} [Our bank (https://bank.example)](javascript:alert) ${yod}`);
    expect(drawnAcross(view(), view().querySelector("bdi")!.parentElement!)).toBe(
      withoutSpaces("Our bank (https://bank.example) (javascript:alert)"),
    );
  });

  it("draws a link in a left-to-right paragraph between the words around it", async () => {
    await openEditing(`see ${bank} for more`);
    expect(drawnLines(view())).toEqual([`see ${pair} for more`]);
  });

  it("draws nothing between the words of a link and its address when the address takes a second line", async () => {
    await page.viewport(420, 800);
    onTestFinished(() => page.viewport(640, 480));
    const long = `https://evil.example/${"quarterly-report/".repeat(5)}x`;
    const after = `${word} `.repeat(6);
    await openEditing(`${word} [Our bank](${long}) ${after}(bank.example) ${word}`);
    expect(drawnLines(piece()).length).toBeGreaterThan(1);
    expect(drawnAcross(view(), piece())).toBe(withoutSpaces(`Our bank (${long})`));
  });

  it.each([
    ["a link alone", "~~[the docs](https://docs.example)~~", "the docs (https://docs.example)", "the docs"],
    [
      "a link inside a sentence",
      "before ~~old: see [the docs](https://docs.example) today~~ after",
      "old: see the docs (https://docs.example) today",
      "the docs",
    ],
    ["a link that cannot be opened", "~~[the docs](javascript:alert)~~", "the docs (javascript:alert)", ""],
    [
      "a linked image",
      "~~![chart](https://docs.example/c.png)~~",
      "chart (https://docs.example/c.png)",
      "chart",
    ],
  ])("draws the line of struck text through %s and its written address", async (_name, source, struck, underlined) => {
    await openEditing(source);
    expect(decorated(view(), "line-through")).toBe(struck);
    expect(decorated(view(), "underline")).toBe(underlined);
  });

  it("draws no line through a link that is not struck", async () => {
    await openEditing("[the docs](https://docs.example)");
    expect(decorated(view(), "line-through")).toBe("");
    expect(decorated(view(), "underline")).toBe("the docs");
  });

  it("does not follow a link in the webview on a click, a Ctrl+click or a middle click", async () => {
    await openEditing("[the docs](https://example.com/docs)");
    const before = window.location.href;
    for (const options of [{}, { modifiers: ["Control" as const] }, { button: "middle" as const }]) {
      await userEvent.click(links()[0]!, options);
    }
    expect(window.location.href).toBe(before);
    expect(view().querySelector("a[href]")).toBeNull();
    expect(vi.mocked(openUrl).mock.calls).toEqual([
      ["https://example.com/docs"],
      ["https://example.com/docs"],
    ]);
  });

  it("says so when the system does not open a link", async () => {
    const add = vi.spyOn(toastManager, "add");
    vi.mocked(openUrl).mockRejectedValueOnce("url not allowed on the opener scope");
    await openEditing("[a](https://example.com)");
    await userEvent.click(links()[0]!);
    await expect
      .poll(() => add.mock.calls.map(([options]) => [options.title, options.description]))
      .toEqual([["The link could not be opened", "url not allowed on the opener scope"]]);
  });
});

/**
 * The text of `view` that has the decoration `line`. An element draws its decorations on the text
 * inside it, but they do not carry into an inline block.
 */
function decorated(view: Element, line: string): string {
  const walker = document.createTreeWalker(view, NodeFilter.SHOW_TEXT);
  let text = "";
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    for (let element = node.parentElement!; element !== view; element = element.parentElement!) {
      const style = getComputedStyle(element);
      if (style.textDecorationLine.split(" ").includes(line)) {
        text += node.textContent;
        break;
      }
      if (style.display === "inline-block") break;
    }
  }
  return text;
}

/** The characters drawn of `element`, line by line, those of each line from left to right. */
function drawnRows(element: Element): { node: Text; character: string }[][] {
  const drawn: { node: Text; middle: number; left: number; character: string }[] = [];
  const walker = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
  const range = document.createRange();
  for (let node = walker.nextNode() as Text | null; node; node = walker.nextNode() as Text | null) {
    for (let index = 0; index < node.length; index++) {
      range.setStart(node, index);
      range.setEnd(node, index + 1);
      const box = range.getBoundingClientRect();
      if (box.width > 0) {
        drawn.push({ node, middle: box.top + box.height / 2, left: box.left, character: node.data[index]! });
      }
    }
  }
  drawn.sort((a, b) => a.middle - b.middle);
  const lines: (typeof drawn)[] = [];
  let last = -Infinity;
  for (const one of drawn) {
    // A line is 22 px high; fonts of one line differ by a few.
    if (one.middle - last > 10) lines.push([]);
    lines.at(-1)!.push(one);
    last = one.middle;
  }
  return lines.map((line) => line.sort((a, b) => a.left - b.left));
}

/** What is drawn of `element`, line by line. */
const drawnLines = (element: Element) =>
  drawnRows(element).map((line) =>
    line
      .map((one) => one.character)
      .join("")
      .trim(),
  );

const withoutSpaces = (text: string) => text.replace(/\s/g, "");

/**
 * Everything of `view` that is drawn from the first to the last character of `part`, read line by line
 * from the left, without spaces.
 */
function drawnAcross(view: Element, part: Element): string {
  const drawn = drawnRows(view).flat();
  const own = drawn.map((one) => part.contains(one.node));
  const across = drawn.slice(own.indexOf(true), own.lastIndexOf(true) + 1);
  return withoutSpaces(across.map((one) => one.character).join(""));
}

describe("line endings", () => {
  it("shows a CRLF text and sends nothing when it is not edited", async () => {
    const core = await openEditing("one\r\ntwo\r\nthree\r\n");
    await focusEditor();
    blur();
    await page.getByRole("button", { name: "Close" }).click();
    await settled();
    expect(described(core)).toEqual([]);
  });

  it("keeps the CRLF of the lines that were not edited", async () => {
    const core = await openEditing("one\r\ntwo\r\nthree\r\n");
    await focusEditor();
    await userEvent.keyboard("{Control>}{Home}{/Control}{End}");
    await userEvent.keyboard("X");
    blur();
    await expect.poll(() => described(core)).toHaveLength(1);
    expect(described(core)).toEqual([{ type: "set_description", id: "t1", text: "oneX\r\ntwo\r\nthree\r\n" }]);
  });

  it("writes CRLF for a line that is added to a CRLF text", async () => {
    const core = await openEditing("one\r\ntwo");
    await typeAtEnd("{Enter}three");
    blur();
    await expect.poll(() => described(core)).toHaveLength(1);
    expect(described(core)).toEqual([{ type: "set_description", id: "t1", text: "one\r\ntwo\r\nthree" }]);
  });

  it("takes a change of the core over into a CRLF text with CRLF", async () => {
    const core = await openEditing("one\r\ntwo\r\nthree\r\n");
    await otherWrites(core, "ONE\r\nnew\r\nTWO\r\nthree\r\n");
    await expect.poll(shownText).toBe("ONE\nnew\nTWO\nthree\n");
    await typeAtEnd("!");
    blur();
    await expect.poll(() => sentTexts(core)).toEqual(["ONE\r\nnew\r\nTWO\r\nthree\r\n!"]);
  });

  it.each([
    ["a CRLF text written with LF", "one\r\ntwo", "one\ntwo", "one\r\ntwo!"],
    ["an LF text written with CRLF", "one\ntwo", "one\r\ntwo", "one\ntwo!"],
  ])("neither takes over nor sends %s", async (_name, text, other, typed) => {
    const core = await openEditing(text, 100);
    await otherWrites(core, other);
    await pause(400);
    await settled();
    expect(shownText()).toBe("one\ntwo");
    expect(described(core)).toEqual([]);
    await typeAtEnd("!");
    blur();
    await expect.poll(() => sentTexts(core)).toEqual([typed]);
  });

  it("reads every break of pasted text as CRLF in a CRLF text", async () => {
    const core = await openEditing("one\r\ntwo");
    await focusEditor();
    await userEvent.keyboard("{Control>}{End}{/Control}");
    const data = new DataTransfer();
    data.setData("text/plain", "x\ny\rz\r\nw");
    editorElement()?.dispatchEvent(
      new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }),
    );
    await expect.poll(shownText).toBe("one\ntwox\ny\nz\nw");
    blur();
    await expect.poll(() => described(core)).toHaveLength(1);
    expect(described(core)).toEqual([{ type: "set_description", id: "t1", text: "one\r\ntwox\r\ny\r\nz\r\nw" }]);
  });

  it("pastes text with LF breaks as lines in a text that is not CRLF-only", async () => {
    const core = await openEditing("one\ntwo");
    await focusEditor();
    await userEvent.keyboard("{Control>}{End}{/Control}");
    const data = new DataTransfer();
    data.setData("text/plain", "x\ny");
    editorElement()?.dispatchEvent(
      new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }),
    );
    await expect.poll(shownText).toBe("one\ntwox\ny");
    blur();
    await expect.poll(() => described(core)).toHaveLength(1);
    expect(described(core)).toEqual([{ type: "set_description", id: "t1", text: "one\ntwox\ny" }]);
  });

  it("sends nothing for a text with mixed line breaks until it is edited, and then writes LF", async () => {
    const core = await openEditing("one\r\ntwo\nthree\r\n");
    await focusEditor();
    blur();
    await settled();
    expect(described(core)).toEqual([]);
    await typeAtEnd("X");
    blur();
    await expect.poll(() => described(core)).toHaveLength(1);
    expect(described(core)).toEqual([{ type: "set_description", id: "t1", text: "one\ntwo\nthree\nX" }]);
  });
});
