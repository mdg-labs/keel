// What is said of a description whose save was not made, or may not have been, once its section has
// gone.
import { clearMocks } from "@tauri-apps/api/mocks";
import { useEffect, useState } from "react";
import { afterEach, beforeEach, describe, expect, it, onTestFinished, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { ToastProvider, toastManager } from "@/components/ui/toast";
import { renderApp } from "@/features/shell/render-app";
import type { CommandError } from "@/lib/bindings.gen";
import { openWorkspace, query } from "@/lib/core";
import { WORKSPACE_INFO_KEY } from "@/lib/use-core";
import { installMatchMedia } from "@/test/match-media";
import { setViewport } from "@/test/viewport";
import { workspaceInfo } from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
import { expectNeverShown } from "@/test/toast-absence";
import { type Core, seed } from "../hierarchy/test-harness";
import { ItemDetailPanel } from "../panel";
import { descriptionSlot } from "./description-section";

/** Never fires in a test: a save in these tests comes from losing focus, or from the panel going away. */
const NEVER = 3_600_000;

const UNKNOWN: CommandError = { kind: "outcome_unknown", message: "storage: it is not known whether it was written" };
const REFUSED: CommandError = { kind: "storage", message: "storage: disk is full" };
const NOT_KNOWN = "It is not known whether the description of KEEL-3 was saved";
const NOT_SAVED = "The description of KEEL-3 was not saved";
const UNNAMED = "It is not known whether the change was made";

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

/** Closes the panel of the harness as a parent does, without any input that moves the focus. */
let removePanel = () => {};
const onRemover = (remove: () => void) => {
  removePanel = remove;
};

function Harness() {
  const [open, setOpen] = useState<string | undefined>("t1");
  useEffect(() => onRemover(() => setOpen(undefined)), []);
  return (
    <ItemDetailPanel
      itemId={open}
      onClose={() => setOpen(undefined)}
      slots={{ description: descriptionSlot({ delay: NEVER }) }}
    />
  );
}

const editor = () => page.getByRole("textbox", { name: "Description" });
const editorElement = () => document.querySelector<HTMLElement>('[aria-label="Description"][role="textbox"]');
const toastButton = (name: string) => page.getByRole("button", { name, exact: true });
const settled = () => query({ type: "list_people" });
const blur = () => (document.activeElement as HTMLElement).blur();
const described = (core: Core) => core.commandsOf("set_description").map((command) => (command as { text: string }).text);

/** The texts of a part of the toasts that are not on their way out. */
const standing = (part: "title" | "description" | "action") =>
  [...document.querySelectorAll(`[data-slot=toast-${part}]`)]
    .filter((found) => !found.closest("[data-ending-style]"))
    .map((found) => found.textContent)
    .sort();

/** Longer than the five seconds after which a toast closes by itself. */
const outlast = () => new Promise((resolve) => setTimeout(resolve, 5500));

function stubClipboard() {
  const writeText = vi.fn().mockResolvedValue(undefined);
  vi.stubGlobal("navigator", { ...navigator, clipboard: { writeText } });
  return writeText;
}

/** Holds the saves back until the returned function is called. */
function hold(core: Core): () => void {
  let release: () => void = () => {};
  core.state.commandGates.set(
    "set_description",
    new Promise<void>((resolve) => {
      release = resolve;
    }),
  );
  return () => {
    core.state.commandGates.delete("set_description");
    release();
  };
}

async function type(keys: string) {
  // The editor is loaded on demand, and hidden while the formatted text is on show.
  await expect.poll(editorElement).not.toBeNull();
  // The formatted text takes the editor's place right after the focus has left it.
  await new Promise<void>((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve())));
  if (!editorElement()?.checkVisibility()) await page.getByRole("button", { name: "Edit description" }).click();
  else await userEvent.click(editor());
  await userEvent.keyboard("{Control>}{End}{/Control}");
  await userEvent.keyboard(keys);
}

async function openPanel(description = "Text") {
  const core = seed();
  core.state.descriptions.set("t1", description);
  const { client } = await renderWithCore(
    <ToastProvider>
      <Harness />
    </ToastProvider>,
  );
  await expect.element(page.getByRole("group", { name: "Description" })).toBeVisible();
  return { core, client };
}

async function close() {
  await page.getByRole("button", { name: "Close", exact: true }).click();
  await expect.element(page.getByRole("textbox", { name: "Title" })).not.toBeInTheDocument();
}

type Client = Awaited<ReturnType<typeof openPanel>>["client"];

async function turnReadOnly(client: Client) {
  client.setQueryData(WORKSPACE_INFO_KEY, workspaceInfo(true));
  await expect.poll(() => editorElement()?.getAttribute("aria-readonly")).toBe("true");
}

describe("the app, left while the outcome of a description save is not known", () => {
  /** Says it once, until dismissed, with the typed text, which `leave` has sent. */
  async function saidOnce(core: Core, leave: () => Promise<void>, wait: boolean) {
    const writeText = stubClipboard();
    const release = hold(core);
    core.state.refuseNext.set("set_description", UNKNOWN);
    await type(" more");
    await leave();
    await expect.poll(() => described(core)).toEqual(["Text more"]);
    release();
    await expect.poll(() => standing("title")).toEqual([NOT_KNOWN]);
    if (wait) await outlast();
    expect(standing("title")).toEqual([NOT_KNOWN]);
    expect(standing("description")).toEqual([UNKNOWN.message]);
    await toastButton("Copy text").click();
    expect(writeText).toHaveBeenCalledWith("Text more");
    await toastButton("Dismiss").click();
    await expect.poll(() => standing("title")).toEqual([]);
  }

  it("says so once from the detail panel, until dismissed, with the text to copy", async () => {
    const core = seed();
    core.state.descriptions.set("t1", "Text");
    await renderApp("/projects/p1/list");
    await page.getByRole("button", { name: "Write the docs", exact: true }).click();
    await saidOnce(core, close, true);
  });

  it("says so once from the item page", async () => {
    // The sidebar's links are on show only in a window of this size.
    await setViewport(1280, 800);
    onTestFinished(() => setViewport(640, 480));
    const core = seed();
    core.state.descriptions.set("t1", "Text");
    const { router } = await renderApp("/projects/p1/list");
    await router.navigate({
      to: "/projects/$projectId/items/$itemId",
      params: { projectId: "p1", itemId: "t1" },
      search: {},
    });
    await saidOnce(
      core,
      async () => {
        await page.getByRole("link", { name: "Trash", exact: true }).click();
        await expect.element(page.getByRole("textbox", { name: "Title" })).not.toBeInTheDocument();
      },
      false,
    );
  });
});

describe("a section that goes after its save has failed", () => {
  it("takes the place of the unnamed toast when the outcome is not known", async () => {
    const { core } = await openPanel();
    core.state.refuseNext.set("set_description", UNKNOWN);
    await type(" more");
    blur();
    await expect.poll(() => standing("title")).toEqual([UNNAMED]);
    await close();
    await expect.poll(() => standing("title")).toEqual([NOT_KNOWN]);
  });

  it("leaves the unnamed toast of a later write on show", async () => {
    const { core } = await openPanel();
    core.state.refuseNext.set("set_description", UNKNOWN);
    await type(" more");
    blur();
    await expect.poll(() => standing("title")).toEqual([UNNAMED]);
    const later: CommandError = { kind: "outcome_unknown", message: "storage: the priority may be written" };
    core.state.refuseNext.set("update_item", later);
    await page.getByRole("combobox", { name: "Priority" }).click();
    await page.getByRole("option", { name: "High", exact: true }).click();
    await expect.poll(() => standing("description")).toEqual([later.message]);
    await close();
    await expect.poll(() => standing("title")).toEqual([UNNAMED, NOT_KNOWN].sort());
    expect(standing("description")).toEqual([UNKNOWN.message, later.message].sort());
  });

  it("does not say that a text was not saved after its unknown save, also when it was edited and put back", async () => {
    const { core, client } = await openPanel();
    core.state.refuseNext.set("set_description", UNKNOWN);
    await type(" more");
    blur();
    await expect.poll(() => standing("title")).toEqual([UNNAMED]);
    await type("x{Backspace}");
    await turnReadOnly(client);
    await close();
    await expect.poll(() => standing("title")).toEqual([NOT_KNOWN]);
    expect(described(core)).toEqual(["Text more"]);
  });

  it("says that a text was not saved once a later save has settled what is stored", async () => {
    const { core, client } = await openPanel();
    core.state.refuseNext.set("set_description", UNKNOWN);
    await type(" more");
    blur();
    await expect.poll(() => standing("title")).toEqual([UNNAMED]);
    await type("!");
    blur();
    await expect.poll(() => core.state.descriptions.get("t1")).toBe("Text more!");
    await settled();
    // The text of the unknown save again, which is not what is stored any more.
    await type("{Backspace}");
    await turnReadOnly(client);
    await close();
    await expect.poll(() => standing("title")).toEqual([UNNAMED, NOT_SAVED].sort());
    expect(described(core)).toEqual(["Text more", "Text more!"]);
  });
});

describe("a section that goes while its save is out", () => {
  /** Types " more", has it sent and holds it. */
  async function send(error?: CommandError) {
    const opened = await openPanel();
    const release = hold(opened.core);
    if (error) opened.core.state.refuseNext.set("set_description", error);
    await type(" more");
    blur();
    await expect.poll(() => described(opened.core)).toEqual(["Text more"]);
    return { ...opened, release };
  }

  const MEANWHILE: [what: string, happen: (client: Client) => Promise<unknown>][] = [
    ["the workspace turns read-only", turnReadOnly],
    ["the workspace is switched", () => openWorkspace("w2")],
  ];

  it.each(MEANWHILE)("says nothing before the save has ended when %s", async (_, happen) => {
    const { client, release } = await send(UNKNOWN);
    await happen(client);
    await close();
    await settled();
    await expectNeverShown(page.getByText(/description of KEEL-3/));
    release();
    await expect.poll(() => standing("title")).toEqual([NOT_KNOWN]);
  });

  it.each(MEANWHILE)("says nothing of a save that was made when %s", async (_, happen) => {
    const { core, client, release } = await send();
    await happen(client);
    await close();
    release();
    await settled();
    await expectNeverShown(page.getByText(/description of KEEL-3/));
    expect(described(core)).toEqual(["Text more"]);
  });

  it.each([
    ["was made", undefined, [NOT_SAVED]],
    ["is refused", REFUSED, [NOT_SAVED]],
    ["has an unknown outcome", UNKNOWN, [UNNAMED, NOT_SAVED]],
  ])("offers what was typed since, which a read-only workspace keeps unsent, when the save %s", async (_, error, titles) => {
    const { core, client, release } = await send(error);
    const writeText = stubClipboard();
    await type("!");
    // Read-only before the blur, which then asks for no second save.
    await turnReadOnly(client);
    blur();
    await close();
    release();
    await expect.poll(() => standing("title")).toEqual([...titles].sort());
    await toastButton("Copy text").click();
    expect(writeText).toHaveBeenCalledWith("Text more!");
    expect(described(core)).toEqual(["Text more"]);
  });

  it.each([
    ["was made", undefined],
    ["is refused", REFUSED],
  ])("sends what was typed since, when the section goes with no blur and the save %s", async (_, error) => {
    const { core, release } = await send(error);
    await type("!");
    // Removing a focused element blurs it, which would ask for the save; the blur is held back.
    document
      .querySelector("[data-slot=description-editor]")!
      .addEventListener("blur", (event) => event.stopPropagation(), true);
    removePanel();
    await expect.element(page.getByRole("textbox", { name: "Title" })).not.toBeInTheDocument();
    release();
    await expect.poll(() => described(core)).toEqual(["Text more", "Text more!"]);
    await settled();
    await expectNeverShown(page.getByText(/description of KEEL-3/));
  });

  it("says nothing when the typing was taken back to the stored text and the save is refused", async () => {
    const { core, release } = await send(REFUSED);
    await type("{Backspace>5/}");
    await close();
    release();
    await settled();
    await expectNeverShown(page.getByText(/description of KEEL-3/));
    expect(described(core)).toEqual(["Text more"]);
  });

  it("says once that it is not known when the typing was taken back to the stored text", async () => {
    const { core, release } = await send(UNKNOWN);
    await type("{Backspace>5/}");
    await close();
    release();
    await expect.poll(() => standing("title")).toEqual([NOT_KNOWN]);
    expect(described(core)).toEqual(["Text more"]);
  });
});

describe("the toast that offers a description's text", () => {
  /** Fails the save of what `keys` type with `error`, once the panel has gone. */
  async function failAfterClose(error: CommandError, keys = " more") {
    const { core } = await openPanel();
    const release = hold(core);
    core.state.refuseNext.set("set_description", error);
    await type(keys);
    await close();
    await expect.poll(() => described(core)).toHaveLength(1);
    release();
  }

  it("stays until dismissed when the save is refused", async () => {
    const writeText = stubClipboard();
    await failAfterClose(REFUSED);
    await expect.poll(() => standing("title")).toEqual([NOT_SAVED]);
    await outlast();
    expect(standing("title")).toEqual([NOT_SAVED]);
    await toastButton("Copy text").click();
    expect(writeText).toHaveBeenCalledWith("Text more");
    await toastButton("Dismiss").click();
    await expect.poll(() => standing("title")).toEqual([]);
  });

  it("outlasts the notice that the core refused the save as read-only", async () => {
    await failAfterClose({ kind: "read_only", message: "read only", doc_version: 9, supported: 2 });
    await expect.poll(() => standing("title")).toEqual([NOT_SAVED, "This workspace is read-only"].sort());
    await outlast();
    expect(standing("title")).toEqual([NOT_SAVED]);
  });

  it("keeps offering the text when it cannot be copied", async () => {
    const writeText = vi.fn().mockRejectedValue(new Error("denied"));
    vi.stubGlobal("navigator", { ...navigator, clipboard: { writeText } });
    const logged = vi.spyOn(console, "error").mockImplementation(() => {});
    await failAfterClose(REFUSED);
    await toastButton("Copy text").click();
    await expect.poll(() => logged.mock.calls.map(([message]) => message)).toContain("Keel: cannot copy the text");
    expect(standing("action")).toEqual(["Copy text"]);
  });

  it("offers only to dismiss it when the text is empty", async () => {
    await failAfterClose(UNKNOWN, "{Backspace>4/}");
    await expect.poll(() => standing("title")).toEqual([NOT_KNOWN]);
    expect(standing("action")).toEqual(["Dismiss"]);
  });
});
