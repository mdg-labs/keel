import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { renderApp } from "@/features/shell/render-app";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore } from "@/test/mock-core";

beforeEach(async () => {
  // Wide enough for the sidebar, which the stylesheet hides below the `md` breakpoint.
  await page.viewport(1280, 800);
});

afterEach(async () => {
  await cleanup();
  clearMocks();
  vi.unstubAllGlobals();
  window.localStorage.clear();
});

describe("App", () => {
  it("mounts the shell with the workspace, the theme switch and the app version", async () => {
    installMatchMedia(false);
    installMockCore();
    await renderApp();
    await expect.element(page.getByRole("button", { name: "My workspace", exact: true })).toBeInTheDocument();
    await expect.element(page.getByRole("group", { name: "Theme" })).toBeInTheDocument();
    await expect.element(page.getByText("Keel 0.0.0")).toBeInTheDocument();
    await expect.element(page.getByText("No projects yet")).toBeInTheDocument();
  });
});
