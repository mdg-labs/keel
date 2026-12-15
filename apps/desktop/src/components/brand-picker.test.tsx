import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { cleanup, render } from "vitest-browser-react";
import { BrandPicker } from "@/components/brand-picker";
import { ThemeProvider } from "@/components/theme-provider";
import { ToastProvider } from "@/components/ui/toast";
import { BRAND_LABELS, BRAND_STORAGE_KEY, BRANDS } from "@/lib/brand";
import { installMatchMedia } from "@/test/match-media";

const root = document.documentElement;

function renderPicker() {
  return render(
    <ThemeProvider>
      <ToastProvider>
        <BrandPicker />
      </ToastProvider>
    </ThemeProvider>,
  );
}

const trigger = () => page.getByRole("button", { name: "Brand colour", exact: true });
const option = (name: string) => page.getByRole("menuitemradio", { name, exact: true });

async function choose(name: string) {
  await trigger().click();
  await option(name).click();
  await expect.element(option(name)).not.toBeInTheDocument();
}

beforeEach(() => {
  installMatchMedia(false);
  window.localStorage.clear();
  root.className = "";
  root.removeAttribute("data-brand");
});

afterEach(async () => {
  await cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe("BrandPicker", () => {
  it("starts on Keel teal with no attribute when nothing is stored", async () => {
    await renderPicker();
    expect(root.hasAttribute("data-brand")).toBe(false);

    await trigger().click();
    await expect.element(option("Keel teal")).toBeChecked();
    await expect.element(option("Blue")).not.toBeChecked();
  });

  it("lists the eight palette entries by name, the current one checked", async () => {
    window.localStorage.setItem(BRAND_STORAGE_KEY, "indigo");
    await renderPicker();
    await trigger().click();

    const items = page.getByRole("menuitemradio");
    await expect.element(items).toHaveLength(BRANDS.length);
    for (const name of BRANDS) {
      await expect.element(option(BRAND_LABELS[name])).toBeInTheDocument();
    }
    await expect.element(option("Indigo")).toBeChecked();
    await expect.element(option("Keel teal")).not.toBeChecked();
  });

  it("applies a stored choice on mount", async () => {
    window.localStorage.setItem(BRAND_STORAGE_KEY, "rose");
    await renderPicker();
    expect(root.getAttribute("data-brand")).toBe("rose");

    await trigger().click();
    await expect.element(option("Rose")).toBeChecked();
  });

  it("falls back to Keel teal for a stored value that is not a palette name", async () => {
    window.localStorage.setItem(BRAND_STORAGE_KEY, "magenta");
    await renderPicker();
    expect(root.hasAttribute("data-brand")).toBe(false);

    await trigger().click();
    await expect.element(option("Keel teal")).toBeChecked();
  });

  it("changes the brand colour at once and stores the choice", async () => {
    await renderPicker();
    const before = getComputedStyle(root).getPropertyValue("--primary");

    await choose("Blue");
    expect(root.getAttribute("data-brand")).toBe("blue");
    expect(window.localStorage.getItem(BRAND_STORAGE_KEY)).toBe("blue");
    expect(getComputedStyle(root).getPropertyValue("--primary")).not.toBe(before);

    await choose("Keel teal");
    expect(root.hasAttribute("data-brand")).toBe(false);
    expect(window.localStorage.getItem(BRAND_STORAGE_KEY)).toBe("teal");
    expect(getComputedStyle(root).getPropertyValue("--primary")).toBe(before);
  });

  it("restores the choice when the app is mounted again", async () => {
    const first = await renderPicker();
    await choose("Violet");
    await first.unmount();
    root.removeAttribute("data-brand");

    await renderPicker();
    expect(root.getAttribute("data-brand")).toBe("violet");
    expect(window.localStorage.getItem(BRAND_STORAGE_KEY)).toBe("violet");
    await trigger().click();
    await expect.element(option("Violet")).toBeChecked();
  });

  it("applies the choice and warns when it cannot be saved", async () => {
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new DOMException("Quota exceeded", "QuotaExceededError");
    });
    await renderPicker();

    await choose("Green");
    expect(root.getAttribute("data-brand")).toBe("green");
    await expect.element(page.getByText("Brand colour not saved")).toBeInTheDocument();
    await trigger().click();
    await expect.element(option("Green")).toBeChecked();
  });

  it("renders with Keel teal when storage cannot be read", async () => {
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
      throw new DOMException("Access denied", "SecurityError");
    });
    await renderPicker();
    expect(root.hasAttribute("data-brand")).toBe(false);
  });

  it("can be used from the keyboard alone", async () => {
    await renderPicker();
    trigger().element().focus();
    await userEvent.keyboard("{Enter}");
    await expect.element(option("Keel teal")).toBeInTheDocument();
    // The menu takes the focus a frame after it appears, and a key sent before that goes to the control.
    await expect.poll(() => document.activeElement?.closest("[role=menu]")).not.toBeNull();

    await userEvent.keyboard("{ArrowDown}{Enter}");
    expect(root.getAttribute("data-brand")).toBe("graphite");
    expect(window.localStorage.getItem(BRAND_STORAGE_KEY)).toBe("graphite");
  });

  it("names the control and explains it in a tooltip", async () => {
    await renderPicker();
    await expect.element(trigger()).toBeInTheDocument();

    await userEvent.hover(trigger().element());
    await expect.element(page.getByText("Brand colour", { exact: true })).toBeInTheDocument();
  });

  it("shows each entry in its own colour, in the light and the dark theme", async () => {
    await renderPicker();
    await trigger().click();
    await expect.element(option("Green")).toBeInTheDocument();

    for (const theme of ["light", "dark"]) {
      root.classList.toggle("dark", theme === "dark");
      const colours = BRANDS.map((name) => {
        const swatch = option(BRAND_LABELS[name]).element().querySelector("[data-brand]");
        if (!swatch) throw new Error(`No swatch for ${name}`);
        return getComputedStyle(swatch).backgroundColor;
      });
      expect(new Set(colours).size).toBe(BRANDS.length);
    }
  });
});
