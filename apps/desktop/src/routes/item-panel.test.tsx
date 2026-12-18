import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { installDetailCore } from "@/features/item-detail/detail-core";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node, person, workflow } from "@/test/mock-core";
import { parseItemSearch } from "./item-search";

function seed() {
  const core = installDetailCore();
  const project = node("p1", "project", "KEEL", "Keel");
  project.workflow = "w1";
  core.state.projects.push(project);
  core.state.workflows.push(
    workflow("w1", [{ id: "s-todo", name: "To do", category: "todo", color: "#6b7280" }]),
  );
  core.state.people.push(person("u1", "Ada Lovelace"));
  const item = node("i1", "task", "KEEL-1", "Write the docs");
  item.status = "s-todo";
  core.state.items.push(item);
  return core;
}

beforeEach(() => {
  installMatchMedia(false);
  window.localStorage.clear();
});

afterEach(async () => {
  await cleanup();
  clearMocks();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  window.localStorage.clear();
});

describe("the item parameter", () => {
  it("opens the panel on a row click in the list and puts the item in the URL", async () => {
    seed();
    const { router } = await renderApp("/projects/p1/list");
    await page.getByRole("button", { name: "Write the docs", exact: true }).click();
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Write the docs");
    expect(router.state.location.search).toMatchObject({ item: "i1" });
    expect(router.state.location.pathname).toBe("/projects/p1/list");
  });

  it("opens the panel directly from a URL with the parameter", async () => {
    seed();
    await renderApp("/projects/p1/list?item=i1");
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Write the docs");
  });

  it("opens the panel on a route that is not the list", async () => {
    seed();
    await renderApp("/projects/p1/board?item=i1");
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Write the docs");
    await expect.element(page.getByTestId("board")).toBeInTheDocument();
  });

  it("closes on Esc by removing the parameter, and keeps the rest of the URL", async () => {
    seed();
    const { router } = await renderApp("/projects/p1/list?sort=title&dir=descending&item=i1");
    await expect.element(page.getByRole("textbox", { name: "Title" })).toBeInTheDocument();
    await userEvent.keyboard("{Escape}");
    await expect.element(page.getByRole("textbox", { name: "Title" })).not.toBeInTheDocument();
    expect(router.state.location.search).toEqual({ sort: "title", dir: "descending" });
  });

  it("shows nothing for an empty parameter", async () => {
    seed();
    await renderApp("/projects/p1/list?item=");
    await expect.element(page.getByRole("button", { name: "Write the docs", exact: true })).toBeInTheDocument();
    expect(document.querySelector("[data-slot=drawer-popup]")).toBeNull();
  });

  it("does not read the item before the workspace is open", async () => {
    const core = seed();
    let open: () => void = () => {};
    core.state.gates.set("workspace_info", new Promise<void>((resolve) => (open = resolve)));
    await renderApp("/projects/p1/list?item=i1");
    await expect.element(page.getByText("Opening your workspace")).toBeInTheDocument();
    expect(core.queriesOf("get_item")).toEqual([]);
    open();
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Write the docs");
  });
});

describe("a workspace that closes while the app and the detail panel are mounted", () => {
  it("shows the shell's error with a retry, and asks every core query again after it", async () => {
    const shell = installMockCore();
    shell.state.projects.push(node("p1", "project", "KEEL", "Keel"));
    shell.state.items.push(node("i1", "task", "KEEL-1", "Task 1"));
    await renderApp("/projects/p1/list");
    await expect.element(page.getByRole("button", { name: "Task 1", exact: true })).toBeInTheDocument();
    const before = shell.callsOf("core_query:items").length;

    shell.state.closed = true;
    await shell.emitChange();
    const alert = page.getByRole("alert");
    await expect
      .element(alert.getByText("The workspace could not be opened", { exact: true }))
      .toBeInTheDocument();
    // The change that closed the workspace names no entity, so it reads the info again, without a retry.
    expect(shell.callsOf("workspace_info").map((call) => call.payload)).toEqual([
      { retry: false },
      { retry: false },
    ]);

    shell.state.items[0].title = "Task 1, renamed";
    await page.getByRole("button", { name: "Try again", exact: true }).click();
    await expect
      .element(page.getByRole("button", { name: "Task 1, renamed", exact: true }))
      .toBeInTheDocument();
    expect(shell.callsOf("workspace_info").map((call) => call.payload)).toEqual([
      { retry: false },
      { retry: false },
      { retry: true },
    ]);
    expect(shell.callsOf("core_query:items").length).toBeGreaterThan(before);
    await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
  });
});

describe("a workspace that closes while the detail panel of an item is open", () => {
  it("shows the panel's item as it is after the retry, and asks for the item again", async () => {
    const shell = installMockCore();
    shell.state.projects.push(node("p1", "project", "KEEL", "Keel"));
    shell.state.items.push(node("i1", "task", "KEEL-1", "Task 1"));
    await renderApp("/projects/p1/list?item=i1");
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Task 1");
    const listed = (title: string) =>
      page.getByRole("button", { name: title, exact: true, includeHidden: true });
    await expect.element(listed("Task 1")).toBeInTheDocument();
    const getItemBefore = shell.callsOf("core_query:get_item").length;
    const itemsBefore = shell.callsOf("core_query:items").length;

    shell.state.closed = true;
    await shell.emitChange();
    await expect
      .element(page.getByRole("alert").getByText("The workspace could not be opened", { exact: true }))
      .toBeInTheDocument();

    shell.state.items[0].title = "Task 1, renamed";
    await page.getByRole("button", { name: "Try again", exact: true }).click();
    await expect.element(listed("Task 1, renamed")).toBeInTheDocument();
    await expect.element(page.getByRole("textbox", { name: "Title" })).toHaveValue("Task 1, renamed");
    expect(shell.callsOf("core_query:get_item").length).toBeGreaterThan(getItemBefore);
    expect(shell.callsOf("core_query:items").length).toBeGreaterThan(itemsBefore);
  });
});

describe("parseItemSearch", () => {
  it("keeps a non-empty string and drops anything else", () => {
    expect(parseItemSearch({ item: "i1" })).toEqual({ item: "i1" });
    expect(parseItemSearch({ item: "" })).toEqual({ item: undefined });
    expect(parseItemSearch({ item: 5 })).toEqual({ item: undefined });
    expect(parseItemSearch({})).toEqual({ item: undefined });
  });
});
