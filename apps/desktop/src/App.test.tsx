import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore } from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
import App from "./App";

afterEach(async () => {
  await cleanup();
  clearMocks();
  vi.unstubAllGlobals();
});

describe("App", () => {
  it("mounts the workspace screen with the theme switch and the app version", async () => {
    installMatchMedia(false);
    installMockCore();
    await renderWithCore(<App />);
    await expect
      .element(page.getByRole("heading", { level: 1, name: "My workspace" }))
      .toBeInTheDocument();
    await expect.element(page.getByRole("group", { name: "Theme" })).toBeInTheDocument();
    await expect.element(page.getByText("Keel 0.0.0")).toBeInTheDocument();
    await expect.element(page.getByText("No projects yet")).toBeInTheDocument();
  });
});
