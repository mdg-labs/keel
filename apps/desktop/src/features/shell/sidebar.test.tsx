// The sidebar's rows, marker and sizes come from the stylesheet, and it is hidden below the `md`
// breakpoint, so the tests run with it in a viewport above it.
import "@/styles/globals.css";
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node } from "@/test/mock-core";
import { renderApp } from "./render-app";

beforeEach(async () => {
  await page.viewport(1280, 800);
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

function withProjects(options: { readOnly?: boolean } = {}) {
  const shell = installMockCore(options);
  shell.state.projects.push(
    node("p1", "project", "KEEL", "Keel"),
    node("p2", "project", "WEB", "Website"),
  );
  return shell;
}

const sidebar = () => document.querySelector("[data-slot=sidebar]") as HTMLElement;

describe("the order of the sidebar", () => {
  it("is the switcher, Search, Activity, the projects, Trash, and Settings at the foot", async () => {
    withProjects();
    await renderApp("/");
    await expect
      .element(page.getByRole("link", { name: "KEEL Keel", exact: true }))
      .toBeInTheDocument();
    const names = [
      ...sidebar().querySelectorAll(
        "[data-sidebar=menu-button], [data-sidebar=group-label]",
      ),
    ].map((element) => element.textContent?.trim());
    expect(names).toEqual([
      "My workspace",
      "Search",
      "Activity",
      "Projects",
      "KEEL Keel",
      "WEB Website",
      "Views",
      "Trash",
      "Settings",
    ]);
    const footer = sidebar().querySelector("[data-slot=sidebar-footer]");
    expect(footer?.contains(page.getByRole("link", { name: "Settings", exact: true }).element())).toBe(
      true,
    );
  });

  it("ends with Settings, the theme switch, the brand picker and the version, in that order", async () => {
    installMockCore();
    await renderApp("/");
    const settings = page.getByRole("link", { name: "Settings", exact: true });
    const theme = page.getByRole("group", { name: "Theme" });
    const brand = page.getByRole("button", { name: "Brand colour", exact: true });
    const version = page.getByText("Keel 0.0.0");
    await expect.element(version).toBeInTheDocument();
    const inOrder = [settings, theme, brand, version].map((locator) => locator.element());
    for (let i = 1; i < inOrder.length; i++) {
      expect(
        inOrder[i - 1].compareDocumentPosition(inOrder[i]) & Node.DOCUMENT_POSITION_FOLLOWING,
      ).toBeTruthy();
    }
    const footer = sidebar().querySelector("[data-slot=sidebar-footer]");
    expect(inOrder.every((element) => footer?.contains(element))).toBe(true);
  });

  it("has no New project row, and creates a project from the button in the group label", async () => {
    withProjects();
    await renderApp("/");
    const add = page.getByRole("button", { name: "New project", exact: true });
    await expect.element(add).toBeInTheDocument();
    expect(page.getByRole("button", { name: "New project" }).elements()).toHaveLength(1);
    expect(add.element().getAttribute("data-sidebar")).toBe("group-action");
    expect(
      [...sidebar().querySelectorAll("[data-sidebar=menu-button]")].some((row) =>
        row.textContent?.includes("New project"),
      ),
    ).toBe(false);

    await add.hover();
    await expect
      .poll(() => document.querySelector("[data-slot=tooltip-popup]")?.textContent)
      .toBe("New project");
    await add.click();
    await expect.element(page.getByRole("dialog", { name: "New project" })).toBeInTheDocument();
  });

  it("collapses the projects from their group label", async () => {
    withProjects();
    await renderApp("/");
    const label = page.getByRole("button", { name: "Projects", exact: true });
    await expect.element(page.getByRole("link", { name: "KEEL Keel", exact: true })).toBeInTheDocument();
    await label.click();
    await expect
      .element(page.getByRole("link", { name: "KEEL Keel", exact: true }))
      .not.toBeInTheDocument();
    await label.click();
    await expect.element(page.getByRole("link", { name: "KEEL Keel", exact: true })).toBeInTheDocument();
  });
});

describe("the command palette button", () => {
  it("is a 28 px outline button with a 16 px icon, like the icons of the sidebar's rows", async () => {
    withProjects();
    await renderApp("/");
    const button = page.getByRole("button", { name: /^Command palette/ });
    await expect.element(button).toBeInTheDocument();
    const element = button.element();
    expect(element.getBoundingClientRect().height).toBe(28);
    expect(element.querySelector("svg")?.getBoundingClientRect().width).toBe(16);
  });
});

describe("the rows of the sidebar", () => {
  it("is 240 px wide on the canvas surface, with 32 px rows of a 16 px icon and a name", async () => {
    withProjects();
    await renderApp("/");
    const link = page.getByRole("link", { name: "KEEL Keel", exact: true });
    await expect.element(link).toBeInTheDocument();
    const container = sidebar().querySelector("[data-slot=sidebar-container]") as HTMLElement;
    expect(container.getBoundingClientRect().width).toBe(240);
    const probe = document.createElement("div");
    probe.className = "bg-surface-canvas";
    document.body.append(probe);
    const canvas = getComputedStyle(probe).backgroundColor;
    probe.remove();
    expect(canvas).not.toBe("rgba(0, 0, 0, 0)");
    const inner = sidebar().querySelector("[data-slot=sidebar-inner]") as HTMLElement;
    expect(getComputedStyle(inner).backgroundColor).toBe(canvas);
    const row = link.element();
    expect(row.getBoundingClientRect().height).toBe(32);
    expect(row.querySelector("svg")?.getBoundingClientRect().width).toBe(16);
  });

  it("marks the current item with a brand-subtle background and a 2 px brand marker", async () => {
    withProjects();
    await renderApp("/projects/p2/list");
    const current = page.getByRole("link", { name: "WEB Website", exact: true });
    const other = page.getByRole("link", { name: "KEEL Keel", exact: true });
    await expect.element(current).toHaveAttribute("aria-current", "page");

    const marker = (element: Element) => getComputedStyle(element, "::before");
    expect(marker(current.element()).width).toBe("2px");
    expect(marker(current.element()).backgroundColor).not.toBe(marker(other.element()).backgroundColor);
    expect(marker(other.element()).backgroundColor).toBe("rgba(0, 0, 0, 0)");
    expect(getComputedStyle(current.element()).backgroundColor).not.toBe("rgba(0, 0, 0, 0)");
    expect(getComputedStyle(other.element()).backgroundColor).toBe("rgba(0, 0, 0, 0)");
  });
});

describe("the new project button", () => {
  it("is enabled in a writable workspace and disabled in a read-only one, which has no project created from it", async () => {
    withProjects();
    await renderApp("/");
    await expect.element(page.getByRole("button", { name: "New project", exact: true })).toBeEnabled();
    await cleanup();

    const shell = withProjects({ readOnly: true });
    await renderApp("/");
    await expect
      .element(page.getByRole("link", { name: "KEEL Keel", exact: true }))
      .toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "New project", exact: true })).toBeDisabled();
    expect(shell.callsOf("core_execute")).toHaveLength(0);
  });
});
