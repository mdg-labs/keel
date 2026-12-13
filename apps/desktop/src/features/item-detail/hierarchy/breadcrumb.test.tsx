// The panel is a drawer and the parent control a popover: both are placed by the stylesheet.
import "@/styles/globals.css";
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { installMatchMedia } from "@/test/match-media";
import { openPanel, seed } from "./test-harness";

/** The labels of the crumbs, in order. */
const crumbs = () =>
  [...document.querySelectorAll("[data-slot=breadcrumb-link]")].map((link) => link.textContent);

beforeEach(() => {
  installMatchMedia(false);
});

afterEach(async () => {
  await cleanup();
  clearMocks();
  vi.restoreAllMocks();
});

describe("the breadcrumb of an item", () => {
  it("shows project, epic and task for a subtask", async () => {
    seed();
    await openPanel("s1");
    await expect.poll(crumbs).toEqual(["Keel", "Docs epic", "Write the docs"]);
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
    await page.getByRole("button", { name: "Write the docs", exact: true }).first().click();
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Write the docs");
    await expect.poll(crumbs).toEqual(["Keel", "Docs epic"]);
    await page.getByRole("navigation", { name: "breadcrumb" }).getByRole("button", { name: "Docs epic" }).click();
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Docs epic");
  });

  it("opens the project through its link", async () => {
    seed();
    const onOpenProject = vi.fn();
    await openPanel("s1", onOpenProject);
    await page.getByRole("navigation", { name: "breadcrumb" }).getByRole("button", { name: "Keel" }).click();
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
    await expect.element(page.getByRole("status", { name: "Loading the place of the item" })).toBeInTheDocument();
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
