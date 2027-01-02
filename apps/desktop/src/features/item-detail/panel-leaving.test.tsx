// What was typed in a field of the detail panel when the panel goes away from under it.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { toastManager } from "@/components/ui/toast";
import { renderApp } from "@/features/shell/render-app";
import type { CommandError, FieldType } from "@/lib/bindings.gen";
import { installMatchMedia } from "@/test/match-media";
import { field, node } from "@/test/mock-core";
import { setViewport } from "@/test/viewport";
import { type Core, seed } from "./hierarchy/test-harness";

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

const title = () => page.getByRole("textbox", { name: "Title" });
const panel = () => document.querySelector<HTMLElement>("[data-slot=drawer-popup]");
const renamed = { type: "update_item", id: "t1", title: "Write better docs" };
const REFUSAL: CommandError = { kind: "validation", message: "invalid: the disk is full" };

/** Opens `t1` from its row of the list, so that the history holds the list without the panel. */
async function openFromList(core: Core = seed()) {
  const { router } = await renderApp("/projects/p1/list");
  await page.getByRole("button", { name: "Write the docs", exact: true }).click();
  await expect.element(title()).toHaveValue("Write the docs");
  await expect.poll(() => document.activeElement?.closest("[data-slot=drawer-popup]")).not.toBeNull();
  return { core, router };
}

/** A second project, to go to from the panel of an item of the first. */
function addProject(core: Core) {
  const other = node("p2", "project", "WEB", "Website");
  other.workflow = "w1";
  core.state.projects.push(other);
}

/** Holds the writes of `type` back until the returned function is called. */
function hold(core: Core, type: string): () => void {
  let release: () => void = () => {};
  core.state.commandGates.set(
    type,
    new Promise<void>((resolve) => {
      release = resolve;
    }),
  );
  return () => release();
}

type Router = Awaited<ReturnType<typeof openFromList>>["router"];

const WAYS: [way: string, leave: (router: Router) => Promise<unknown> | void][] = [
  ["the window's history", (router) => router.history.back()],
  ["the close button", () => page.getByRole("button", { name: "Close", exact: true }).click()],
  [
    "a click outside",
    async () => {
      // Wider than the panel, and clicked once it has slid in, so that the point is beside it.
      await expect.poll(() => panel()?.getBoundingClientRect().right).toBe(window.innerWidth);
      await page
        .elementLocator(document.querySelector("[data-slot=drawer-viewport]")!)
        .click({ position: { x: 5, y: 5 } });
    },
  ],
  [
    "another project's address",
    (router) => router.navigate({ to: "/projects/$projectId/list", params: { projectId: "p2" }, search: {} }),
  ],
];

describe("leaving the detail panel with something typed in the title", () => {
  afterEach(async () => {
    await setViewport(640, 480);
  });

  it.each(WAYS)("sends it when the panel is left through %s", async (_, leave) => {
    await setViewport(1024, 768);
    const core = seed();
    addProject(core);
    const { router } = await openFromList(core);
    await title().fill("Write better docs");
    await leave(router);
    await expect.element(title()).not.toBeInTheDocument();
    await expect.poll(() => core.commandsOf("update_item")).toEqual([renamed]);
  });

  it("puts the held title back on Escape, and closes on the next with nothing sent", async () => {
    const { core } = await openFromList();
    await title().fill("Write better docs");
    await userEvent.keyboard("{Escape}");
    await expect.element(title()).toHaveValue("Write the docs");
    await userEvent.keyboard("{Escape}");
    await expect.element(title()).not.toBeInTheDocument();
    expect(core.commandsOf("update_item")).toEqual([]);
  });

  it("sends it for the item it was typed for when the history puts another item in the panel", async () => {
    const { core, router } = await openFromList();
    await page.getByRole("button", { name: "Subtask KEEL-6 Proofread", exact: true }).click();
    await expect.element(title()).toHaveValue("Proofread");
    await title().fill("Proofread twice");
    router.history.back();
    await expect.element(title()).toHaveValue("Write the docs");
    await expect.poll(() => core.commandsOf("update_item")).toEqual([
      { type: "update_item", id: "s1", title: "Proofread twice" },
    ]);
    // The focus stays in the panel, which Escape then closes.
    expect(panel()?.contains(document.activeElement)).toBe(true);
  });

  it("sends it before the palette takes the focus, from which a project is switched to", async () => {
    const core = seed();
    addProject(core);
    const { router } = await openFromList(core);
    await title().fill("Write better docs");
    await userEvent.keyboard("{Control>}k{/Control}");
    await expect.element(page.getByRole("combobox", { name: "Search items or run a command" })).toHaveFocus();
    await expect.poll(() => core.commandsOf("update_item")).toEqual([renamed]);
    await userEvent.keyboard("Website");
    await page.getByRole("option", { name: /Website/ }).first().click();
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p2/list");
    expect(core.commandsOf("update_item")).toEqual([renamed]);
  });
});

const FIELDS: [type: FieldType, name: string, typed: string, value: unknown][] = [
  ["text", "Notes", "By Friday", "By Friday"],
  ["number", "Estimate", "12", 12],
  ["url", "Link", "https://example.com/docs", "https://example.com/docs"],
];

/** Opens `t1` with a custom field of `type` and types `typed` into it, without leaving the field. */
async function typeIntoField(type: FieldType, name: string, typed: string) {
  const core = seed();
  core.state.fields.push(field("f1", name, type));
  core.state.projects[0]!.enabled_fields = ["f1"];
  const opened = await openFromList(core);
  if (type !== "text") await page.getByRole("button", { name, exact: true }).click();
  const input = page.getByRole("textbox", { name, exact: true });
  await input.fill(typed);
  await expect.element(input).toHaveFocus();
  return { ...opened, input };
}

describe("leaving the detail panel with something typed in a custom field", () => {
  it.each(FIELDS)("sends a typed %s value when the history closes the panel", async (type, name, typed, value) => {
    const { core, router } = await typeIntoField(type, name, typed);
    router.history.back();
    await expect.element(title()).not.toBeInTheDocument();
    await expect.poll(() => core.commandsOf("set_field_value")).toEqual([
      { type: "set_field_value", item: "t1", field: "f1", value },
    ]);
  });

  it.each(FIELDS)("says that a typed %s value was not saved once the panel is gone", async (type, name, typed) => {
    const { core, router } = await typeIntoField(type, name, typed);
    const release = hold(core, "set_field_value");
    core.state.refuseNext.set("set_field_value", REFUSAL);
    router.history.back();
    await expect.element(title()).not.toBeInTheDocument();
    release();
    await expect
      .element(page.getByText(`The change to the field "${name}" of KEEL-3 was not saved`, { exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByText(REFUSAL.message, { exact: true })).toBeInTheDocument();
  });
});

const NOT_RENAMED = "The change to the title of KEEL-3 was not saved";

describe("a write that fails on the way out of the detail panel", () => {
  const close = () => page.getByRole("button", { name: "Close", exact: true });

  it("is said in a toast that gives the typed text, when it fails after the panel is gone", async () => {
    const { core } = await openFromList();
    const writeText = vi.fn().mockResolvedValue(undefined);
    vi.stubGlobal("navigator", { ...navigator, clipboard: { writeText } });
    const release = hold(core, "update_item");
    core.state.refuseNext.set("update_item", REFUSAL);
    await title().fill("Write better docs");
    await close().click();
    await expect.element(title()).not.toBeInTheDocument();
    release();
    await expect.element(page.getByText(NOT_RENAMED, { exact: true })).toBeInTheDocument();
    await expect.element(page.getByText(REFUSAL.message, { exact: true })).toBeInTheDocument();
    await page.getByRole("button", { name: "Copy text" }).click();
    expect(writeText).toHaveBeenCalledWith("Write better docs");
  });

  it("is said in a toast when it failed as the panel was being closed", async () => {
    const { core } = await openFromList();
    core.state.refuseNext.set("update_item", REFUSAL);
    await title().fill("Write better docs");
    // The button takes the focus as the pointer goes down on it; the core can answer before the click.
    (close().element() as HTMLElement).focus();
    await expect.element(page.getByRole("alert")).toHaveTextContent(REFUSAL.message);
    await expect.element(page.getByText(NOT_RENAMED, { exact: true })).not.toBeInTheDocument();
    await close().click();
    await expect.element(title()).not.toBeInTheDocument();
    await expect.element(page.getByText(NOT_RENAMED, { exact: true })).toBeInTheDocument();
  });

  it("is said when the panel gives way to the item's page", async () => {
    const { core, router } = await openFromList();
    const release = hold(core, "update_item");
    core.state.refuseNext.set("update_item", REFUSAL);
    await title().fill("Write better docs");
    await page.getByRole("button", { name: "Open as page" }).click();
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p1/items/t1");
    await expect.poll(() => panel()).toBeNull();
    release();
    await expect.element(page.getByText(NOT_RENAMED, { exact: true })).toBeInTheDocument();
  });

  it("is said for a chosen value that is refused after the panel is gone", async () => {
    const { core } = await openFromList();
    const release = hold(core, "update_item");
    core.state.refuseNext.set("update_item", REFUSAL);
    await page.getByRole("combobox", { name: "Priority" }).click();
    await page.getByRole("option", { name: "High", exact: true }).click();
    await close().click();
    await expect.element(title()).not.toBeInTheDocument();
    release();
    await expect
      .element(page.getByText("The change to the priority of KEEL-3 was not saved", { exact: true }))
      .toBeInTheDocument();
  });
});

const UNKNOWN: CommandError = { kind: "outcome_unknown", message: "storage: it is not known whether it was written" };
const notKnown = (name: string) => `It is not known whether the change to the ${name} of KEEL-3 was saved`;
const toastTitles = () =>
  [...document.querySelectorAll("[data-slot=toast-title]")].map((found) => found.textContent);
/** The texts of a part of the toasts that are not on their way out. */
const standing = (part: "title" | "description") =>
  [...document.querySelectorAll(`[data-slot=toast-${part}]`)]
    .filter((found) => !found.closest("[data-ending-style]"))
    .map((found) => found.textContent)
    .sort();

describe("a write of the detail panel whose outcome is not known", () => {
  const close = () => page.getByRole("button", { name: "Close", exact: true });
  const toastButton = (name: string) => page.getByRole("button", { name, exact: true });

  it("is said once, naming the change, until dismissed, with the typed text to copy", async () => {
    const { core } = await openFromList();
    const writeText = vi.fn().mockResolvedValue(undefined);
    vi.stubGlobal("navigator", { ...navigator, clipboard: { writeText } });
    const release = hold(core, "update_item");
    core.state.refuseNext.set("update_item", UNKNOWN);
    await title().fill("Write better docs");
    await close().click();
    await expect.element(title()).not.toBeInTheDocument();
    release();
    await expect.element(page.getByText(notKnown("title"), { exact: true })).toBeInTheDocument();
    // Longer than the five seconds after which a toast closes by itself.
    await new Promise((resolve) => setTimeout(resolve, 5500));
    expect(toastTitles()).toEqual([notKnown("title")]);
    await toastButton("Copy text").click();
    expect(writeText).toHaveBeenCalledWith("Write better docs");
    await toastButton("Dismiss").click();
    await expect.poll(toastTitles).toEqual([]);
  });

  it("takes the place of the unnamed toast that was on show while the panel was open", async () => {
    const { core } = await openFromList();
    core.state.refuseNext.set("update_item", UNKNOWN);
    await title().fill("Write better docs");
    // As above: the button has the focus, and the core has answered, before the click.
    (close().element() as HTMLElement).focus();
    await expect.poll(toastTitles).toEqual(["It is not known whether the change was made"]);
    await close().click();
    await expect.element(title()).not.toBeInTheDocument();
    await expect.poll(toastTitles).toEqual([notKnown("title")]);
  });

  it("leaves the toast of a later write on show, so that both outcomes stay said", async () => {
    const { core } = await openFromList();
    core.state.refuseNext.set("update_item", UNKNOWN);
    await title().fill("Write better docs");
    (close().element() as HTMLElement).focus();
    const unnamed = "It is not known whether the change was made";
    await expect.poll(toastTitles).toEqual([unnamed]);
    const later: CommandError = { kind: "outcome_unknown", message: "storage: the priority may be written" };
    core.state.refuseNext.set("update_item", later);
    await page.getByRole("combobox", { name: "Priority" }).click();
    await page.getByRole("option", { name: "High", exact: true }).click();
    await expect.poll(() => standing("description")).toEqual([later.message]);
    await close().click();
    await expect.element(title()).not.toBeInTheDocument();
    await expect.element(page.getByText(notKnown("title"), { exact: true })).toBeInTheDocument();
    expect(standing("title")).toEqual([unnamed, notKnown("title")].sort());
    expect(standing("description")).toEqual([UNKNOWN.message, later.message].sort());
  });

  it("is said once for a chosen value, with Dismiss", async () => {
    const { core } = await openFromList();
    const release = hold(core, "update_item");
    core.state.refuseNext.set("update_item", UNKNOWN);
    await page.getByRole("combobox", { name: "Priority" }).click();
    await page.getByRole("option", { name: "High", exact: true }).click();
    await close().click();
    await expect.element(title()).not.toBeInTheDocument();
    release();
    await expect.poll(toastTitles).toEqual([notKnown("priority")]);
    await toastButton("Dismiss").click();
    await expect.poll(toastTitles).toEqual([]);
  });
});
