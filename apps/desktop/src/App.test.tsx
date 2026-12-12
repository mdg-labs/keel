import { clearMocks } from "@tauri-apps/api/mocks";
import { cleanup, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { installMatchMedia } from "@/test/match-media";
import { installMockCore } from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
import App from "./App";

afterEach(() => {
  cleanup();
  clearMocks();
  vi.unstubAllGlobals();
});

describe("App", () => {
  it("mounts the workspace screen with the theme switch and the app version", async () => {
    installMatchMedia(false);
    installMockCore();
    renderWithCore(<App />);
    expect(await screen.findByRole("heading", { level: 1, name: "My workspace" })).toBeTruthy();
    expect(screen.getByRole("group", { name: "Theme" })).toBeTruthy();
    expect(await screen.findByText("Keel 0.0.0")).toBeTruthy();
    expect(await screen.findByText("No projects yet")).toBeTruthy();
  });
});
