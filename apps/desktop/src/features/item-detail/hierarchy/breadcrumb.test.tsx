// The panel is a drawer and the parent control a popover: both are placed by the stylesheet.
import "@/styles/globals.css";
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { installMatchMedia } from "@/test/match-media";
import { openPanel, seed } from "./test-harness";

/** The labels of the crumbs of the path in the panel's header bar, in order. */
const crumbs = () =>
  [...document.querySelectorAll("[data-slot=item-panel-bar] nav li")].map((crumb) => crumb.textContent);

const path = () => page.getByRole("navigation", { name: "Item path" });

beforeEach(() => {
  installMatchMedia(false);
});

afterEach(async () => {
  await cleanup();
  clearMocks();
  vi.restoreAllMocks();
});

describe("the path of an item in the header bar", () => {
  it("shows project, epic and task for a subtask", async () => {
    seed();
    await openPanel("s1");
    await expect.poll(crumbs).toEqual(["Keel", "Docs epic", "Write the docs"]);
  });

  it("shows the path once: the hierarchy section has no breadcrumb of its own", async () => {
    seed();
    await openPanel("s1");
    await expect.poll(crumbs).toEqual(["Keel", "Docs epic", "Write the docs"]);
    expect(document.querySelectorAll('nav[aria-label="Item path"]')).toHaveLength(1);
    expect(document.querySelector("[data-slot=item-detail-hierarchy] nav")).toBeNull();
  });

  it("shows project and epic for a task, and only the project for an epic", async () => {
    seed();
    await openPanel("t1");
    await expect.poll(crumbs).toEqual(["Keel", "Docs epic"]);
    await cleanup();
    await openPanel("e1");
    await expect.poll(crumbs).toEqual(["Keel"]);
  });

  it("opens an ancestor in the panel", async () => {
    seed();
    await openPanel("s1");
    await path().getByRole("button", { name: "Write the docs", exact: true }).click();
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Write the docs");
    await expect.poll(crumbs).toEqual(["Keel", "Docs epic"]);
    await path().getByRole("button", { name: "Docs epic", exact: true }).click();
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Docs epic");
  });

  it("opens the project through its link", async () => {
    seed();
    const onOpenProject = vi.fn();
    await openPanel("s1", onOpenProject);
    await path().getByRole("button", { name: "Keel", exact: true }).click();
    expect(onOpenProject).toHaveBeenCalledExactlyOnceWith("p1");
  });

  it("follows the item when it moves under another parent", async () => {
    const core = seed();
    await openPanel("t1");
    await expect.poll(crumbs).toEqual(["Keel", "Docs epic"]);
    core.state.parents.set("t1", "e2");
    await core.emitChange([{ type: "item", id: "t1" }]);
    await expect.poll(crumbs).toEqual(["Keel", "Other epic"]);
  });

  it("shows a loading state while the ancestors are read", async () => {
    const core = seed();
    let release: () => void = () => {};
    core.state.gates.set("get_item:e1", new Promise<void>((resolve) => (release = resolve)));
    await openPanel("t1");
    await expect.element(page.getByRole("status", { name: "Loading the path of the item" })).toBeInTheDocument();
    release();
    await expect.poll(crumbs).toEqual(["Keel", "Docs epic"]);
  });

  it("shows why the ancestors could not be read, and reads them again on retry", async () => {
    const core = seed();
    core.state.failNextQuery.set("get_item:t1", { kind: "storage", message: "No parents today." });
    await openPanel("s1");
    await expect.element(page.getByText("No parents today.", { exact: true })).toBeInTheDocument();
    await page.getByRole("button", { name: "Try again" }).click();
    await expect.poll(crumbs).toEqual(["Keel", "Docs epic", "Write the docs"]);
  });
});
