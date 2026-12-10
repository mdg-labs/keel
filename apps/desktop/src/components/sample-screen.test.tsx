import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import App from "@/App";
import { installMatchMedia } from "@/test/match-media";

afterEach(() => {
  cleanup();
  clearMocks();
  vi.unstubAllGlobals();
});

describe("SampleScreen", () => {
  it("names the command palette dialog", async () => {
    installMatchMedia(false);
    mockIPC((command) => {
      if (command === "app_info") return { name: "Keel", version: "0.0.0" };
      throw new Error(`unexpected command ${command}`);
    });
    render(<App />);
    expect(screen.queryByRole("dialog")).toBeNull();

    fireEvent.keyDown(document, { key: "k", ctrlKey: true });

    expect(await screen.findByRole("dialog", { name: "Command palette" })).toBeTruthy();
  });
});
