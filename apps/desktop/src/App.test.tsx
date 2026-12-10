import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { installMatchMedia } from "@/test/match-media";
import App from "./App";

afterEach(() => {
  cleanup();
  clearMocks();
  vi.unstubAllGlobals();
});

describe("App", () => {
  it("renders the sample screen with the theme switch and the app version", async () => {
    installMatchMedia(false);
    mockIPC((command) => {
      if (command === "app_info") return { name: "Keel", version: "0.0.0" };
      throw new Error(`unexpected command ${command}`);
    });
    render(<App />);
    expect(screen.getByRole("heading", { level: 1, name: "Inbox" })).toBeTruthy();
    expect(screen.getByRole("group", { name: "Theme" })).toBeTruthy();
    expect(await screen.findByText("Keel 0.0.0")).toBeTruthy();
  });
});
