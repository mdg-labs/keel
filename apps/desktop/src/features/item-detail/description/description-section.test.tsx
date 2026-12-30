// The frame, the placeholder and the alert are laid out by the stylesheet, and the editor takes its
// colours from the theme tokens it defines.
import { clearMocks } from "@tauri-apps/api/mocks";
import { StrictMode, useEffect, useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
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

/** Never fires in a test: a save in these tests comes from losing focus, or from the panel going away. */
const NEVER = 3_600_000;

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
  await expect.element(editor()).toBeVisible();
  return core;
}

async function typeAtEnd(text: string) {
  await userEvent.click(editor());
  await userEvent.keyboard("{Control>}{End}{/Control}");
  await userEvent.keyboard(text);
}

beforeEach(() => {
  installMatchMedia(false);
});

afterEach(async () => {
  vi.useRealTimers();
  await cleanup();
  clearMocks();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("the description section", () => {
  it("shows the description as Markdown text under the name Description", async () => {
    const core = seed();
    core.state.descriptions.set("t1", "# Plan\n\nSome **bold** text.\n");
    await open();
    await expect.element(editor()).toBeVisible();
    expect(shownText()).toBe("# Plan\n\nSome **bold** text.\n");
    expect(page.getByRole("heading", { name: "Description" }).elements()).toHaveLength(1);
  });

  it("starts with a 28 px section header with the name in weight 600 and no action", async () => {
    seed();
    await open();
    await expect.element(editor()).toBeVisible();
    const header = document.querySelector("[data-slot=item-detail-description] [data-slot=panel-section-header]");
    expect(header?.getBoundingClientRect().height).toBe(28);
    const heading = page.getByRole("heading", { name: "Description" }).element();
    expect(getComputedStyle(heading).fontWeight).toBe("600");
    expect(getComputedStyle(heading).fontSize).toBe("13px");
    expect(header?.querySelector("button")).toBeNull();
  });

  it("has no box until it is focused, and sets its text in Body size", async () => {
    seed();
    await open();
    await expect.element(editor()).toBeVisible();
    const frame = () => document.querySelector("[data-slot=description-frame]") as HTMLElement;
    expect(getComputedStyle(frame()).borderTopColor).toBe("rgba(0, 0, 0, 0)");
    const scroller = document.querySelector(".cm-scroller") as HTMLElement;
    expect(getComputedStyle(scroller).fontSize).toBe("14px");
    expect(getComputedStyle(scroller).lineHeight).toBe("22px");
    await userEvent.click(editor());
    await expect.poll(() => getComputedStyle(frame()).borderTopColor).not.toBe("rgba(0, 0, 0, 0)");
  });

  it("invites a description when there is none", async () => {
    seed();
    await open();
    await expect.element(editor()).toBeVisible();
    await expect.element(page.getByText("Add a description. Markdown is supported.")).toBeVisible();
  });

  it("shows a loading state until the editor is loaded", async () => {
    seed();
    let release: () => void = () => {};
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    await open({ load: () => gate.then(() => import("./editor")) });
    await expect.element(page.getByRole("status", { name: "Loading description" })).toBeVisible();
    expect(editorElement()).toBeNull();
    release();
    await expect.element(editor()).toBeVisible();
    await expect.element(page.getByRole("status", { name: "Loading description" })).not.toBeInTheDocument();
  });

  it("shows an error with a retry when the editor cannot be loaded", async () => {
    seed();
    let attempts = 0;
    await open({
      load: () => {
        attempts += 1;
        return attempts === 1 ? Promise.reject(new Error("chunk failed")) : import("./editor");
      },
    });
    await expect.element(page.getByText("The description editor could not be loaded")).toBeVisible();
    await expect.element(page.getByText("chunk failed")).toBeVisible();
    await page.getByRole("button", { name: "Try again" }).click();
    await expect.element(editor()).toBeVisible();
    expect(attempts).toBe(2);
  });
});

describe("saving", () => {
  it("sends nothing when the section is opened and closed without an edit", async () => {
    const core = await openEditing("Some text\n");
    await userEvent.click(editor());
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
    await expect.element(editor()).toBeVisible();
    await userEvent.click(editor());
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
    await userEvent.click(editor());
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
    await userEvent.click(editor());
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
    await expect.element(editor()).toBeVisible();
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
    await userEvent.click(editor());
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
    await expect.element(editor()).toBeVisible();
    await expect.poll(() => editorElement()?.getAttribute("aria-readonly")).toBe("true");
    return core;
  }

  it("shows the text, which cannot be typed into, pasted over or cut, and can be selected", async () => {
    const core = await openReadOnly("Some text\nSecond line");
    await userEvent.click(editor());
    await userEvent.keyboard("{Control>}{End}{/Control}");
    await userEvent.keyboard("typed{Backspace}{Enter}");
    await userEvent.keyboard("{Control>}a{/Control}");
    expect(window.getSelection()?.toString()).toBe("Some text\nSecond line");
    await userEvent.keyboard("{Control>}x{/Control}{Delete}");
    expect(shownText()).toBe("Some text\nSecond line");
    await settled();
    expect(described(core)).toEqual([]);
  });

  it("sends nothing after the debounce, on blur or when the panel is closed", async () => {
    const core = await openReadOnly("Text");
    await typeAtEnd(" more");
    await new Promise((resolve) => setTimeout(resolve, 150));
    blur();
    await page.getByRole("button", { name: "Close" }).click();
    await expect.element(page.getByRole("textbox", { name: "Title" })).not.toBeInTheDocument();
    await settled();
    expect(core.calls.filter((call) => call.command === "core_execute")).toEqual([]);
  });

  it("keeps a text typed before the workspace became read-only out of the core, and offers it in a toast", async () => {
    const add = vi.spyOn(toastManager, "add");
    const core = seed();
    core.state.descriptions.set("t1", "Text");
    const client = await open({ delay: 100 });
    await expect.element(editor()).toBeVisible();
    await typeAtEnd(" more");
    // The workspace turns read-only before the debounce has run.
    client.setQueryData(WORKSPACE_INFO_KEY, workspaceInfo(true));
    await new Promise((resolve) => setTimeout(resolve, 300));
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
      await expect.element(editor()).toBeVisible();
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
      await userEvent.click(editor());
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

      client.setQueryData(WORKSPACE_INFO_KEY, workspaceInfo(false));
      await expect.poll(() => described(core)).toHaveLength(2);
      expect(described(core).map((command) => (command as { text: string }).text)).toEqual(["Start1", "Start12"]);
      await expect.poll(() => core.state.descriptions.get("t1")).toBe("Start12");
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
    await userEvent.click(editor());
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
    ["on blur", NEVER, async () => blur()],
    ["once typing pauses", 400, async () => {}],
    ["when the panel is closed", NEVER, async () => page.getByRole("button", { name: "Close" }).click()],
  ])("sends exactly the editor's text %s after a change by someone else", async (_name, delay, save) => {
    const core = await openEditing("Alpha\nBeta", delay);
    await typeAtEnd("!");
    await otherWrites(core, "ALPHA\nBeta");
    expect(shownText()).toBe("Alpha\nBeta!");
    await save();
    await expect.poll(() => sentTexts(core)).toEqual(["Alpha\nBeta!"]);
    await settled();
    await frames();
    expect(core.state.descriptions.get("t1")).toBe("Alpha\nBeta!");
  });

  it("does not bring a change that its save overwrote back into the editor when focus leaves", async () => {
    const core = await openEditing("Alpha\nBeta", 150);
    await typeAtEnd("!");
    await otherWrites(core, "Alpha\nBeta\nRemote line");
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
    await expect.element(editor()).toBeVisible();
    await userEvent.click(editor());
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
    await userEvent.click(editor());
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
    await typeAtEnd("x");
    await userEvent.keyboard("{Backspace}");
    await otherWrites(core, "remote");
    await pause(400);
    expect(shownText()).toBe("abc");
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
    await userEvent.click(editor());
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
    await userEvent.click(editor());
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
    await userEvent.click(editor());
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
      await typeAtEnd("{Enter}X");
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
      await typeAtEnd("{Enter}X");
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
      await userEvent.click(editor());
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
      await userEvent.click(editor());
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
      await userEvent.click(editor());
      await userEvent.keyboard("{Control>}{End}{/Control}{Backspace}{Backspace}");
      expect(shownText()).toBe("a");
      blur();
      await expect.poll(shownText).toBe("remote");
      await settled();
      expect(described(core)).toHaveLength(1);
    });

    it("takes the core's text over at once when the typing was taken back before the save failed", async () => {
      const core = await openEditing("abc");
      await userEvent.click(editor());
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
    await userEvent.click(editor());
    await userEvent.keyboard("{Control>}a{/Control}");
    await userEvent.keyboard(text.replaceAll("\n", "{Enter}"));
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
    await userEvent.click(editor());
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
    await userEvent.click(editor());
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
    await userEvent.click(editor());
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
    await userEvent.click(editor());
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
    await expect.element(editor()).toBeVisible();
    expect(page.getByRole("textbox", { name: "Description" }).elements()).toHaveLength(1);
    await userEvent.click(editor());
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
  const HOSTILE =
    '<script>window.__pwned = 1</script>\n<img src="x" onerror="window.__pwned = 1">\n<a href="https://example.com/x">link</a>\n';

  it("renders HTML in the text inert: it is shown as text and nothing is created from it", async () => {
    const core = await openEditing(HOSTILE);
    await settled();
    const section = document.querySelector('[data-slot="item-detail-description"]') as HTMLElement;
    expect(section.textContent).toContain("<script>window.__pwned = 1</script>");
    expect(section.textContent).toContain('<img src="x" onerror="window.__pwned = 1">');
    expect(section.querySelector("script, img, iframe, object, embed, style[nonce], a")).toBeNull();
    expect(section.querySelector("[onerror], [onclick]")).toBeNull();
    expect((window as unknown as { __pwned?: number }).__pwned).toBeUndefined();
    expect(described(core)).toEqual([]);
  });

  it("does not follow a link on a click, a Ctrl+click or a middle click", async () => {
    const core = await openEditing(
      "See [the docs](https://example.com/docs) and https://example.com/bare for more.\n",
    );
    const before = window.location.href;
    const section = document.querySelector('[data-slot="item-detail-description"]') as HTMLElement;
    expect(section.querySelector("a[href]")).toBeNull();
    for (const options of [
      {},
      { modifiers: ["Control"] as const },
      { button: "middle" as const },
    ]) {
      await editor().click({ position: { x: 60, y: 12 }, ...options });
    }
    expect(window.location.href).toBe(before);
    expect(section.querySelector("a[href]")).toBeNull();
    await settled();
    expect(described(core)).toEqual([]);
  });
});

describe("line endings", () => {
  it("shows a CRLF text and sends nothing when it is not edited", async () => {
    const core = await openEditing("one\r\ntwo\r\nthree\r\n");
    await userEvent.click(editor());
    blur();
    await page.getByRole("button", { name: "Close" }).click();
    await settled();
    expect(described(core)).toEqual([]);
  });

  it("keeps the CRLF of the lines that were not edited", async () => {
    const core = await openEditing("one\r\ntwo\r\nthree\r\n");
    await userEvent.click(editor());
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
    await userEvent.click(editor());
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
    await userEvent.click(editor());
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
    await userEvent.click(editor());
    blur();
    await settled();
    expect(described(core)).toEqual([]);
    await typeAtEnd("X");
    blur();
    await expect.poll(() => described(core)).toHaveLength(1);
    expect(described(core)).toEqual([{ type: "set_description", id: "t1", text: "one\ntwo\nthree\nX" }]);
  });
});
