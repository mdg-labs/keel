import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup, render } from "vitest-browser-react";
import { SampleScreen } from "@/components/sample-screen";
import { ThemeProvider } from "@/components/theme-provider";
import { AnchoredToastProvider, ToastProvider } from "@/components/ui/toast";
import { installMatchMedia } from "@/test/match-media";

afterEach(async () => {
  await cleanup();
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
    await render(
      <ThemeProvider>
        <ToastProvider>
          <AnchoredToastProvider>
            <SampleScreen />
          </AnchoredToastProvider>
        </ToastProvider>
      </ThemeProvider>,
    );
    await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();

    await userEvent.keyboard("{Control>}k{/Control}");

    await expect
      .element(page.getByRole("dialog", { name: "Command palette" }))
      .toBeInTheDocument();
  });
});
