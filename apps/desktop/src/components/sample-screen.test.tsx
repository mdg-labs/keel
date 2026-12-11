import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { SampleScreen } from "@/components/sample-screen";
import { ThemeProvider } from "@/components/theme-provider";
import { AnchoredToastProvider, ToastProvider } from "@/components/ui/toast";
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
    render(
      <ThemeProvider>
        <ToastProvider>
          <AnchoredToastProvider>
            <SampleScreen />
          </AnchoredToastProvider>
        </ToastProvider>
      </ThemeProvider>,
    );
    expect(screen.queryByRole("dialog")).toBeNull();

    fireEvent.keyDown(document, { key: "k", ctrlKey: true });

    expect(await screen.findByRole("dialog", { name: "Command palette" })).toBeTruthy();
  });
});
