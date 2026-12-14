import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { cleanup, render } from "vitest-browser-react";
import { KeelMark } from "@/components/keel-mark";
import { ThemeProvider } from "@/components/theme-provider";
import { ToastProvider } from "@/components/ui/toast";
import { BRAND_STORAGE_KEY } from "@/lib/brand";
import { THEME_STORAGE_KEY } from "@/lib/theme";
import { installMatchMedia } from "@/test/match-media";
import "@/styles/globals.css";

const root = document.documentElement;
const LOGO_TEAL = "rgb(20, 184, 166)";

function renderMark(mark = <KeelMark size={40} />) {
  return render(
    <ThemeProvider>
      <ToastProvider>
        <div className="text-foreground" data-testid="surface">
          {mark}
        </div>
      </ToastProvider>
    </ThemeProvider>,
  );
}

/** The fills of the three bars, left to right, and the text colour of the surface around them. */
function colours() {
  const bars = [...document.querySelectorAll<SVGRectElement>("[data-slot=keel-mark] rect")];
  const surface = document.querySelector("[data-testid=surface]");
  if (!surface) throw new Error("the surface is not rendered");
  return {
    fills: bars.map((bar) => getComputedStyle(bar).fill),
    foreground: getComputedStyle(surface).color,
    brand: getComputedStyle(root).getPropertyValue("--brand").trim(),
  };
}

beforeEach(() => {
  installMatchMedia(false);
  window.localStorage.clear();
  root.className = "";
  root.removeAttribute("data-brand");
});

afterEach(async () => {
  await cleanup();
  vi.unstubAllGlobals();
  window.localStorage.clear();
  root.className = "";
  root.removeAttribute("data-brand");
});

describe("KeelMark", () => {
  it("draws the outer bars in the text colour and the middle bar in the logo teal, in light and in dark", async () => {
    window.localStorage.setItem(THEME_STORAGE_KEY, "light");
    await renderMark();
    const light = colours();
    expect(light.fills).toHaveLength(3);
    expect(light.fills[0]).toBe(light.foreground);
    expect(light.fills[2]).toBe(light.foreground);
    expect(light.fills[1]).toBe(LOGO_TEAL);
    await cleanup();

    window.localStorage.setItem(THEME_STORAGE_KEY, "dark");
    await renderMark();
    expect(root.classList.contains("dark")).toBe(true);
    const dark = colours();
    expect(dark.fills[0]).toBe(dark.foreground);
    expect(dark.fills[2]).toBe(dark.foreground);
    expect(dark.fills[1]).toBe(LOGO_TEAL);
    // The outer bars follow the theme: they are not the same colour in the two.
    expect(dark.foreground).not.toBe(light.foreground);
  });

  it("keeps the middle bar teal when another brand colour is chosen", async () => {
    window.localStorage.setItem(THEME_STORAGE_KEY, "light");
    await renderMark();
    const teal = colours();
    await cleanup();

    window.localStorage.setItem(BRAND_STORAGE_KEY, "indigo");
    await renderMark();
    expect(root.getAttribute("data-brand")).toBe("indigo");
    const indigo = colours();
    expect(indigo.brand).not.toBe(teal.brand);
    expect(indigo.fills[1]).toBe(LOGO_TEAL);
    expect(indigo.fills[0]).toBe(indigo.foreground);
  });

  it("is an image named Keel on its own and hidden from assistive technology next to a name", async () => {
    await renderMark();
    await expect.element(page.getByRole("img", { name: "Keel", exact: true })).toBeInTheDocument();
    await cleanup();

    await renderMark(<KeelMark decorative size={20} />);
    await expect.element(page.getByRole("img")).not.toBeInTheDocument();
    const mark = document.querySelector("[data-slot=keel-mark]");
    expect(mark?.getAttribute("aria-hidden")).toBe("true");
    expect(mark?.getAttribute("width")).toBe("20");
  });
});
