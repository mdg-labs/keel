// The bars are sized by the stylesheet, and the sidebar is hidden below the `md` breakpoint.
import "@/styles/globals.css";
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node } from "@/test/mock-core";
import { renderApp } from "./render-app";

type Shell = ReturnType<typeof installMockCore>;

function seed(titleOfFirst = "Keel"): Shell {
  const shell = installMockCore();
  shell.state.projects.push(
    node("p1", "project", "KEEL", titleOfFirst),
    node("p2", "project", "WEB", "Website"),
    node("p3", "project", "OPS", "Operations"),
  );
  return shell;
}

beforeEach(async () => {
  await page.viewport(1024, 800);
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

const heading = () => page.getByRole("heading", { level: 1 });
const switcher = (name = "Keel") => page.getByRole("button", { name, exact: true });
const bar = () => document.querySelector<HTMLElement>("[data-slot=header-bar]");

describe("the project switch in the header bar", () => {
  it("is the project's name as the page heading and a button, after the workspace", async () => {
    seed();
    await renderApp("/projects/p1/list");
    await expect.element(heading()).toHaveTextContent("Keel");
    expect(page.getByRole("heading", { level: 1 }).elements()).toHaveLength(1);
    await expect.element(switcher()).toBeInTheDocument();
    expect(switcher().element().closest("h1")).toBe(heading().element());
    expect(heading().element().closest("[data-slot=header-bar]")).not.toBeNull();
    const crumbs = [...(bar()?.querySelectorAll("[data-slot=breadcrumb-item]") ?? [])].map(
      (item) => item.textContent,
    );
    expect(crumbs).toEqual(["My workspace", "Keel"]);
  });

  it("offers the other live projects, not the open one, and opens the chosen one in the same view", async () => {
    seed();
    const { router } = await renderApp("/projects/p1/board");
    await switcher().click();
    await expect.element(page.getByRole("menuitem", { name: /Website/ })).toBeInTheDocument();
    await expect.element(page.getByRole("menuitem", { name: /Operations/ })).toBeInTheDocument();
    expect(page.getByRole("menuitem", { name: /Keel/ }).elements()).toHaveLength(0);

    await page.getByRole("menuitem", { name: /Website/ }).click();
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p2/board");
    await expect.element(heading()).toHaveTextContent("Website");
    await expect
      .poll(() => window.localStorage.getItem("keel.last-open"))
      .toBe(JSON.stringify({ projectId: "p2", view: "board" }));
  });

  it("opens the list of the chosen project when the list is open, without the filter of this one", async () => {
    seed();
    const { router } = await renderApp("/projects/p1/list?sort=title&dir=descending&group=status");
    await switcher().click();
    await page.getByRole("menuitem", { name: /Operations/ }).click();
    await expect.poll(() => router.state.location.pathname).toBe("/projects/p3/list");
    expect(router.state.location.search).toEqual({});
  });

  it("says so when there is no other project", async () => {
    const shell = installMockCore();
    shell.state.projects.push(node("p1", "project", "KEEL", "Keel"));
    await renderApp("/projects/p1/list");
    await switcher().click();
    await expect.element(page.getByRole("menuitem", { name: "No other projects" })).toBeInTheDocument();
  });

  it("truncates a long name at 1024 px and keeps the bar's actions in view", async () => {
    seed("A project whose name is far too long to fit in the header bar of a narrow window ".repeat(3));
    await renderApp("/projects/p1/list");
    await expect.element(heading()).toBeInTheDocument();
    const element = bar() as HTMLElement;
    expect(element.scrollWidth).toBeLessThanOrEqual(element.clientWidth);
    const name = element.querySelector("h1 span.truncate") as HTMLElement;
    expect(name.scrollWidth).toBeGreaterThan(name.clientWidth);
    const slot = element.querySelector("[data-slot=header-actions]") as HTMLElement;
    expect(slot.getBoundingClientRect().right).toBeLessThanOrEqual(element.getBoundingClientRect().right);
  });
});
