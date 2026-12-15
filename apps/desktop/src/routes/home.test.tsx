import "@/styles/globals.css";
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore, node, refuse } from "@/test/mock-core";

beforeEach(async () => {
  await page.viewport(1024, 768);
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

function emptyState() {
  return document.querySelector("[data-slot=empty-state]");
}

describe("home", () => {
  it("shows an empty workspace as an empty state with the action that creates a project", async () => {
    installMockCore();
    await renderApp("/");
    await expect.element(page.getByText("This workspace is empty", { exact: true })).toBeInTheDocument();
    expect(emptyState()?.querySelector("[data-slot=empty-media] svg")).not.toBeNull();
    const action = emptyState()?.querySelector("button");
    expect(action?.textContent).toBe("New project");

    action?.click();
    await expect.element(page.getByRole("dialog", { name: "New project" })).toBeInTheDocument();
  });

  it("disables the empty workspace's new project button in a read-only workspace", async () => {
    const shell = installMockCore({ readOnly: true });
    await renderApp("/");
    await expect.element(page.getByText("This workspace is empty", { exact: true })).toBeInTheDocument();
    const action = emptyState()?.querySelector("button") as HTMLButtonElement;
    expect(action.textContent).toBe("New project");
    expect(action.disabled).toBe(true);

    action.click();
    expect(document.querySelector("[role=dialog]")).toBeNull();
    expect(shell.callsOf("core_execute")).toEqual([]);
  });

  it("opens the project that its dialog created", async () => {
    const shell = installMockCore();
    const { router } = await renderApp("/");
    await expect.element(page.getByText("This workspace is empty", { exact: true })).toBeInTheDocument();
    emptyState()?.querySelector("button")?.click();
    await page.getByRole("textbox", { name: "Name", exact: true }).fill("Mobile app");
    await page.getByRole("button", { name: "Create project", exact: true }).click();
    await expect.poll(() => shell.callsOf("core_execute:create_project").length).toBe(1);
    await expect.poll(() => router.state.location.pathname).toMatch(/^\/projects\/[^/]+\/list$/);
  });

  it("asks for a project in a workspace that has some, as an empty state without an action", async () => {
    const shell = installMockCore();
    shell.state.projects.push(node("p1", "project", "KEEL", "Keel"));
    await renderApp("/");
    await expect.element(page.getByText("No project open", { exact: true })).toBeInTheDocument();
    expect(emptyState()?.querySelector("[data-slot=empty-media] svg")).not.toBeNull();
    expect(emptyState()?.querySelector("button")).toBeNull();
    await expect.element(page.getByText("This workspace is empty", { exact: true })).not.toBeInTheDocument();
  });

  it("never shows a failed read of the projects as an empty workspace", async () => {
    const shell = installMockCore();
    shell.state.failNext.set(
      "core_query:list_projects",
      refuse({ kind: "storage", message: "the index is rebuilding" }),
    );
    await renderApp("/");
    await expect
      .element(page.getByText("The projects could not be loaded", { exact: true }))
      .toBeInTheDocument();
    expect(emptyState()).toBeNull();
    await expect.element(page.getByText("This workspace is empty", { exact: true })).not.toBeInTheDocument();
    await expect.element(page.getByText("No project open", { exact: true })).not.toBeInTheDocument();
  });

  it("draws the page's skeleton once the read has waited, and no empty state while it does", async () => {
    const shell = installMockCore();
    let release = () => {};
    shell.state.gates.set(
      "core_query:list_projects",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderApp("/");
    await expect.element(page.getByRole("button", { name: "My workspace", exact: true })).toBeInTheDocument();
    expect(emptyState()).toBeNull();
    await expect
      .poll(() => document.querySelectorAll("[data-slot=reading-page] [role=status]").length, {
        timeout: 2000,
      })
      .toBe(1);
    release();
    await expect.element(page.getByText("This workspace is empty", { exact: true })).toBeInTheDocument();
  });
});

describe("the window before the workspace is open", () => {
  it("centres the start-up spinner line in the window", async () => {
    const shell = installMockCore();
    let release = () => {};
    shell.state.gates.set(
      "workspace_info",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderApp("/");
    const spinner = page.getByRole("status", { name: "Opening your workspace", exact: true });
    await expect.element(spinner).toBeInTheDocument();
    const line = (spinner.element().parentElement as HTMLElement).getBoundingClientRect();
    expect(Math.abs(line.x + line.width / 2 - window.innerWidth / 2)).toBeLessThan(2);
    expect(Math.abs(line.y + line.height / 2 - window.innerHeight / 2)).toBeLessThan(2);
    release();
    await expect.element(page.getByRole("button", { name: "My workspace", exact: true })).toBeInTheDocument();
  });

  it("centres the error state of a workspace that cannot be opened, with its retry, and shows no empty state", async () => {
    const shell = installMockCore();
    shell.state.startupError = { kind: "startup", message: "held by another process" };
    await renderApp("/");
    const alert = page.getByRole("alert");
    await expect.element(alert).toHaveAttribute("data-size", "view");
    await expect.element(alert.getByRole("button", { name: "Try again", exact: true })).toBeInTheDocument();
    const rect = alert.element().getBoundingClientRect();
    expect(Math.abs(rect.x + rect.width / 2 - window.innerWidth / 2)).toBeLessThan(2);
    expect(Math.abs(rect.y + rect.height / 2 - window.innerHeight / 2)).toBeLessThan(2);
    expect(emptyState()).toBeNull();
    await expect.element(page.getByText("This workspace is empty", { exact: true })).not.toBeInTheDocument();
  });
});
