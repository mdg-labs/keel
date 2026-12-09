import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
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

function choose(label: string) {
  fireEvent.click(screen.getByRole("button", { name: label }));
}

beforeEach(() => {
  window.localStorage.clear();
  root.className = "";
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe("ThemeSwitch", () => {
  it("sets and removes the dark class on <html> and persists the choice", () => {
    installMatchMedia(false);
    renderSwitch();
    expect(root.classList.contains("dark")).toBe(false);

    choose("Dark theme");
    expect(root.classList.contains("dark")).toBe(true);
    expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe("dark");

    choose("Light theme");
    expect(root.classList.contains("dark")).toBe(false);
    expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe("light");
  });

  it("follows the OS setting in system mode", () => {
    const media = installMatchMedia(true);
    window.localStorage.setItem(THEME_STORAGE_KEY, "light");
    renderSwitch();
    expect(root.classList.contains("dark")).toBe(false);

    choose("System theme");
    expect(root.classList.contains("dark")).toBe(true);

    act(() => media.setPrefersDark(false));
    expect(root.classList.contains("dark")).toBe(false);

    act(() => media.setPrefersDark(true));
    expect(root.classList.contains("dark")).toBe(true);
  });

  it("ignores OS changes while an explicit theme is chosen", () => {
    const media = installMatchMedia(false);
    window.localStorage.setItem(THEME_STORAGE_KEY, "light");
    renderSwitch();

    act(() => media.setPrefersDark(true));
    expect(root.classList.contains("dark")).toBe(false);
  });

  it("restores the stored theme on start", () => {
    installMatchMedia(false);
    window.localStorage.setItem(THEME_STORAGE_KEY, "dark");
    renderSwitch();

    expect(root.classList.contains("dark")).toBe(true);
    expect(screen.getByRole("button", { name: "Dark theme" }).getAttribute("aria-pressed")).toBe(
      "true",
    );
  });

  it("falls back to the system theme for an unknown stored value", () => {
    installMatchMedia(true);
    window.localStorage.setItem(THEME_STORAGE_KEY, "sepia");
    renderSwitch();

    expect(root.classList.contains("dark")).toBe(true);
    expect(
      screen.getByRole("button", { name: "System theme" }).getAttribute("aria-pressed"),
    ).toBe("true");
  });

  it("renders with the system theme when storage cannot be read", () => {
    installMatchMedia(true);
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
      throw new DOMException("Access denied", "SecurityError");
    });
    renderSwitch();

    expect(root.classList.contains("dark")).toBe(true);
  });

  it("renders light when the OS preference is unavailable", () => {
    vi.stubGlobal("matchMedia", undefined);
    renderSwitch();

    expect(root.classList.contains("dark")).toBe(false);
    choose("Dark theme");
    expect(root.classList.contains("dark")).toBe(true);
  });

  it("applies the theme and warns when it cannot be saved", async () => {
    installMatchMedia(false);
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new DOMException("Quota exceeded", "QuotaExceededError");
    });
    renderSwitch();

    choose("Dark theme");
    expect(root.classList.contains("dark")).toBe(true);
    expect(await screen.findByText("Theme not saved")).toBeTruthy();
  });
});
