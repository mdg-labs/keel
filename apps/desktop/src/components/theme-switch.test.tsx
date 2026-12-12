import { act } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup, render } from "vitest-browser-react";
import { ThemeProvider } from "@/components/theme-provider";
import { ThemeSwitch } from "@/components/theme-switch";
import { ToastProvider } from "@/components/ui/toast";
import { THEME_STORAGE_KEY } from "@/lib/theme";
import { installMatchMedia } from "@/test/match-media";

const root = document.documentElement;

function renderSwitch() {
  return render(
    <ThemeProvider>
      <ToastProvider>
        <ThemeSwitch />
      </ToastProvider>
    </ThemeProvider>,
  );
}

function themeButton(label: string) {
  return page.getByRole("button", { name: label, exact: true });
}

async function choose(label: string) {
  await themeButton(label).click();
}

beforeEach(() => {
  window.localStorage.clear();
  root.className = "";
});

afterEach(async () => {
  await cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe("ThemeSwitch", () => {
  it("sets and removes the dark class on <html> and persists the choice", async () => {
    installMatchMedia(false);
    await renderSwitch();
    expect(root.classList.contains("dark")).toBe(false);

    await choose("Dark theme");
    expect(root.classList.contains("dark")).toBe(true);
    expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe("dark");

    await choose("Light theme");
    expect(root.classList.contains("dark")).toBe(false);
    expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe("light");
  });

  it("follows the OS setting in system mode", async () => {
    const media = installMatchMedia(true);
    window.localStorage.setItem(THEME_STORAGE_KEY, "light");
    await renderSwitch();
    expect(root.classList.contains("dark")).toBe(false);

    await choose("System theme");
    expect(root.classList.contains("dark")).toBe(true);

    await act(async () => media.setPrefersDark(false));
    expect(root.classList.contains("dark")).toBe(false);

    await act(async () => media.setPrefersDark(true));
    expect(root.classList.contains("dark")).toBe(true);
  });

  it("ignores OS changes while an explicit theme is chosen", async () => {
    const media = installMatchMedia(false);
    window.localStorage.setItem(THEME_STORAGE_KEY, "light");
    await renderSwitch();

    await act(async () => media.setPrefersDark(true));
    expect(root.classList.contains("dark")).toBe(false);
  });

  it("restores the stored theme on start", async () => {
    installMatchMedia(false);
    window.localStorage.setItem(THEME_STORAGE_KEY, "dark");
    await renderSwitch();

    expect(root.classList.contains("dark")).toBe(true);
    await expect.element(themeButton("Dark theme")).toHaveAttribute("aria-pressed", "true");
  });

  it("falls back to the system theme for an unknown stored value", async () => {
    installMatchMedia(true);
    window.localStorage.setItem(THEME_STORAGE_KEY, "sepia");
    await renderSwitch();

    expect(root.classList.contains("dark")).toBe(true);
    await expect.element(themeButton("System theme")).toHaveAttribute("aria-pressed", "true");
  });

  it("renders with the system theme when storage cannot be read", async () => {
    installMatchMedia(true);
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
      throw new DOMException("Access denied", "SecurityError");
    });
    await renderSwitch();

    expect(root.classList.contains("dark")).toBe(true);
  });

  it("renders light when the OS preference is unavailable", async () => {
    vi.stubGlobal("matchMedia", undefined);
    await renderSwitch();

    expect(root.classList.contains("dark")).toBe(false);
    await choose("Dark theme");
    expect(root.classList.contains("dark")).toBe(true);
  });

  it("applies the theme and warns when it cannot be saved", async () => {
    installMatchMedia(false);
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new DOMException("Quota exceeded", "QuotaExceededError");
    });
    await renderSwitch();

    await choose("Dark theme");
    expect(root.classList.contains("dark")).toBe(true);
    await expect.element(page.getByText("Theme not saved")).toBeInTheDocument();
  });
});
