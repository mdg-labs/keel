import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup, render } from "vitest-browser-react";
import { ThemeProvider } from "@/components/theme-provider";
import { ThemeSwitch } from "@/components/theme-switch";
import { ToastProvider } from "@/components/ui/toast";
import { THEME_STORAGE_KEY } from "@/lib/theme";
import { installMatchMedia } from "@/test/match-media";
import {
  canMatchScreenshots,
  fontsReady,
  releasePointer,
  SCREENSHOT_SKIP_REASON,
} from "@/test/screenshot";

const root = document.documentElement;

async function renderSwitch(theme: "light" | "dark") {
  installMatchMedia(false);
  window.localStorage.setItem(THEME_STORAGE_KEY, theme);
  await render(
    <ThemeProvider>
      <ToastProvider>
        <div className="inline-flex bg-background p-4" data-testid="theme-switch-shot">
          <ThemeSwitch />
        </div>
      </ToastProvider>
    </ThemeProvider>,
  );
  await fontsReady();
  await releasePointer();
  return page.getByTestId("theme-switch-shot");
}

beforeEach((context) => {
  context.skip(!canMatchScreenshots, SCREENSHOT_SKIP_REASON);
  window.localStorage.clear();
  root.className = "";
});

afterEach(async () => {
  await cleanup();
  vi.unstubAllGlobals();
  window.localStorage.clear();
  root.className = "";
});

describe("ThemeSwitch screenshots", () => {
  it("matches the baseline in the light theme", async () => {
    const target = await renderSwitch("light");
    expect(root.classList.contains("dark")).toBe(false);
    await expect.element(target).toMatchScreenshot("theme-switch-light");
  });

  it("matches the baseline in the dark theme", async () => {
    const target = await renderSwitch("dark");
    expect(root.classList.contains("dark")).toBe(true);
    await expect.element(target).toMatchScreenshot("theme-switch-dark");
  });
});
