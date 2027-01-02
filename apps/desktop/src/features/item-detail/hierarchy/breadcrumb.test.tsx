// The panel is a drawer and the parent control a popover: both are placed by the stylesheet.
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

const bar = () => document.querySelector("[data-slot=item-panel-bar]") as HTMLElement;
const rect = (element: Element) => element.getBoundingClientRect();
const hidden = () => page.getByRole("button", { name: "Show the rest of the path", exact: true });

/** Gives the project, the epic and the task names that do not fit the bar side by side. */
function longNames(core: ReturnType<typeof seed>) {
  core.state.projects[0]!.title = "Website relaunch for the whole product family";
  core.state.items.find((item) => item.id === "e1")!.title = "Design system and brand refresh across every page";
  core.state.items.find((item) => item.id === "t1")!.title = "Write the documentation of every component";
  return [
    "Website relaunch for the whole product family",
    "Design system and brand refresh across every page",
    "Write the documentation of every component",
  ] as const;
}

/** The key is on one line, in full, inside the bar, and its copy icon starts after it. */
function expectKeyWhole(key: string) {
  const button = page.getByRole("button", { name: `Copy key ${key}` }).element();
  const text = button.querySelector<HTMLElement>("[data-slot=item-key]")!;
  const icon = button.querySelector("svg")!;
  expect(text.textContent).toBe(key);
  expect(text.scrollWidth).toBeLessThanOrEqual(text.clientWidth + 1);
  expect(rect(text).height).toBeLessThanOrEqual(16);
  expect(rect(icon).left - rect(text).right).toBeGreaterThanOrEqual(4);
  expect(rect(button).right).toBeLessThanOrEqual(rect(bar()).right);
}

describe("a path too long for the bar", () => {
  afterEach(async () => {
    await page.viewport(414, 896);
  });

  it("keeps the project and the direct parent and lists the rest under …", async () => {
    await page.viewport(1024, 768);
    const core = seed();
    const [project, epic, task] = longNames(core);
    await openPanel("s1");
    await expect.poll(crumbs).toEqual([project, "…", task]);
    expectKeyWhole("KEEL-6");
    await expect.element(page.getByRole("button", { name: "Parent options" })).toBeVisible();
    await hidden().click();
    await page.getByRole("menuitem", { name: epic }).click();
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue(epic);
  });

  it("truncates a project and a direct parent that have nothing between them to collapse", async () => {
    await page.viewport(480, 800);
    const core = seed();
    const [project, epic] = longNames(core);
    await openPanel("t1");
    await expect.poll(crumbs).toEqual([project, epic]);
    await expect.element(hidden()).not.toBeInTheDocument();
    const path = document.querySelector<HTMLElement>("[data-slot=item-panel-bar] nav")!;
    await expect.poll(() => path.scrollWidth - path.clientWidth).toBeLessThanOrEqual(0);
    expectKeyWhole("KEEL-3");
  });

  it("measures the path anew when what it names is renamed", async () => {
    await page.viewport(1024, 768);
    const core = seed();
    const [project, , task] = longNames(core);
    await openPanel("s1");
    await expect.poll(crumbs).toEqual([project, "…", task]);
    core.state.projects[0]!.title = "Keel";
    core.state.items.find((item) => item.id === "e1")!.title = "Docs epic";
    core.state.items.find((item) => item.id === "t1")!.title = "Write the docs";
    await core.emitChange([{ type: "item", id: "t1" }]);
    await expect.poll(crumbs).toEqual(["Keel", "Docs epic", "Write the docs"]);
  });

  it("shows the whole path again when the bar has room for it", async () => {
    await page.viewport(360, 800);
    seed();
    await openPanel("s1");
    await expect.poll(crumbs).toEqual(["Keel", "…", "Write the docs"]);
    await page.viewport(1024, 768);
    await expect.poll(crumbs).toEqual(["Keel", "Docs epic", "Write the docs"]);
    await expect.element(hidden()).not.toBeInTheDocument();
    await page.viewport(360, 800);
    await expect.poll(crumbs).toEqual(["Keel", "…", "Write the docs"]);
  });
});
