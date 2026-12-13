// The names of the child buttons are made of spans that the stylesheet lays out as blocks.
import "@/styles/globals.css";
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { seed } from "./hierarchy/test-harness";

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

describe("the hierarchy section in the detail panel of the app", () => {
  const crumb = (name: string) =>
    page.getByRole("navigation", { name: "breadcrumb" }).getByRole("button", { name, exact: true });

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
