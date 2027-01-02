// What was typed in a field of an item's page when the page is left and the write then fails.
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { toastManager } from "@/components/ui/toast";
import { renderApp } from "@/features/shell/render-app";
import type { CommandError, FieldType } from "@/lib/bindings.gen";
import { installMatchMedia } from "@/test/match-media";
import { field } from "@/test/mock-core";
import { setViewport } from "@/test/viewport";
import { type Core, seed } from "./hierarchy/test-harness";

beforeEach(async () => {
  // The sidebar's links are on show only in a window of this size.
  await setViewport(1280, 800);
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
  await setViewport(640, 480);
});

const PAGE = "/projects/p1/items/t1";
const title = () => page.getByRole("textbox", { name: "Title" });
const REFUSAL: CommandError = { kind: "validation", message: "invalid: the disk is full" };
const UNKNOWN: CommandError = { kind: "outcome_unknown", message: "storage: it is not known whether it was written" };
const notSaved = (name: string) => `The change to the ${name} of KEEL-3 was not saved`;
const notKnown = (name: string) => `It is not known whether the change to the ${name} of KEEL-3 was saved`;
const said = (text: string) => page.getByText(text, { exact: true });
const toastButton = (name: string) => page.getByRole("button", { name, exact: true });
const toastTitles = () =>
  [...document.querySelectorAll("[data-slot=toast-title]")].map((found) => found.textContent);

/** Opens the page of `t1` from the list of its project, which Back then returns to. */
async function openPage(core: Core = seed()) {
  const { router } = await renderApp("/projects/p1/list");
  await router.navigate({
    to: "/projects/$projectId/items/$itemId",
    params: { projectId: "p1", itemId: "t1" },
    search: {},
  });
  expect(router.state.location.pathname).toBe(PAGE);
  await expect.element(title()).toHaveValue("Write the docs");
  return { core, router };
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

function stubClipboard() {
  const writeText = vi.fn().mockResolvedValue(undefined);
  vi.stubGlobal("navigator", { ...navigator, clipboard: { writeText } });
  return writeText;
}

type Router = Awaited<ReturnType<typeof openPage>>["router"];

const WAYS: [way: string, leave: (router: Router) => Promise<unknown> | void][] = [
  ["a sidebar link", () => page.getByRole("link", { name: "Trash", exact: true }).click()],
  ["Back", (router) => router.history.back()],
];

describe.each(WAYS)("leaving the item page through %s", (_, leave) => {
  /** Leaves the page with the field in focus, and has the write answered once the page is gone. */
  async function leaveAndAnswer(core: Core, router: Router, type: string, failure: CommandError) {
    const release = hold(core, type);
    core.state.refuseNext.set(type, failure);
    await leave(router);
    await expect.element(title()).not.toBeInTheDocument();
    release();
  }

  it("says that a typed title was not saved, with the text to copy", async () => {
    const { core, router } = await openPage();
    const writeText = stubClipboard();
    await title().fill("Write better docs");
    await leaveAndAnswer(core, router, "update_item", REFUSAL);
    await expect.element(said(notSaved("title"))).toBeInTheDocument();
    await expect.element(said(REFUSAL.message)).toBeInTheDocument();
    await toastButton("Copy text").click();
    expect(writeText).toHaveBeenCalledWith("Write better docs");
    expect(core.commandsOf("update_item")).toEqual([
      { type: "update_item", id: "t1", title: "Write better docs" },
    ]);
  });

  const FIELDS: [type: FieldType, name: string, typed: string, value: unknown][] = [
    ["text", "Notes", "By Friday", "By Friday"],
    ["number", "Estimate", "12", 12],
    ["url", "Link", "https://example.com/docs", "https://example.com/docs"],
  ];

  it.each(FIELDS)("says that a typed %s value was not saved, with the text to copy", async (type, name, typed, value) => {
    const core = seed();
    core.state.fields.push(field("f1", name, type));
    core.state.projects[0]!.enabled_fields = ["f1"];
    const { router } = await openPage(core);
    const writeText = stubClipboard();
    if (type !== "text") await page.getByRole("button", { name, exact: true }).click();
    const input = page.getByRole("textbox", { name, exact: true });
    await input.fill(typed);
    await expect.element(input).toHaveFocus();
    await leaveAndAnswer(core, router, "set_field_value", REFUSAL);
    await expect.element(said(notSaved(`field "${name}"`))).toBeInTheDocument();
    await expect.element(said(REFUSAL.message)).toBeInTheDocument();
    await toastButton("Copy text").click();
    expect(writeText).toHaveBeenCalledWith(typed);
    expect(core.commandsOf("set_field_value")).toEqual([
      { type: "set_field_value", item: "t1", field: "f1", value },
    ]);
  });

  it("says once, until dismissed, that it is not known whether the title was saved", async () => {
    const { core, router } = await openPage();
    const writeText = stubClipboard();
    await title().fill("Write better docs");
    await leaveAndAnswer(core, router, "update_item", UNKNOWN);
    await expect.element(said(notKnown("title"))).toBeInTheDocument();
    // Longer than the five seconds after which a toast closes by itself.
    await new Promise((resolve) => setTimeout(resolve, 5500));
    expect(toastTitles()).toEqual([notKnown("title")]);
    await toastButton("Copy text").click();
    expect(writeText).toHaveBeenCalledWith("Write better docs");
    await toastButton("Dismiss").click();
    await expect.poll(toastTitles).toEqual([]);
  });
});

describe("a write of the item page that fails around the time the page is left", () => {
  const trash = () => page.getByRole("link", { name: "Trash", exact: true });

  it("is said in a toast when it had failed before the page was left", async () => {
    const { core } = await openPage();
    core.state.refuseNext.set("update_item", REFUSAL);
    await title().fill("Write better docs");
    // The link takes the focus as the pointer goes down on it; the core can answer before the click.
    (trash().element() as HTMLElement).focus();
    await expect.element(said(REFUSAL.message)).toBeInTheDocument();
    await expect.element(said(notSaved("title"))).not.toBeInTheDocument();
    await trash().click();
    await expect.element(title()).not.toBeInTheDocument();
    await expect.element(said(notSaved("title"))).toBeInTheDocument();
  });

  it("names the item it was for when another item's page has taken its place", async () => {
    const { core, router } = await openPage();
    const release = hold(core, "update_item");
    core.state.refuseNext.set("update_item", REFUSAL);
    await title().fill("Write better docs");
    await page.getByRole("button", { name: "Subtask KEEL-6 Proofread", exact: true }).click();
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p1/items/s1");
    await expect.element(title()).toHaveValue("Proofread");
    release();
    await expect.element(said(notSaved("title"))).toBeInTheDocument();
  });

  it("is said for a chosen value too", async () => {
    const { core } = await openPage();
    const release = hold(core, "update_item");
    core.state.refuseNext.set("update_item", REFUSAL);
    await page.getByRole("combobox", { name: "Priority" }).click();
    await page.getByRole("option", { name: "High", exact: true }).click();
    await trash().click();
    await expect.element(title()).not.toBeInTheDocument();
    release();
    await expect.element(said(notSaved("priority"))).toBeInTheDocument();
  });
});
