import { afterEach, describe, expect, it } from "vitest";
import { cleanup, render } from "vitest-browser-react";
import { applyBrand, BRANDS, DEFAULT_BRAND, type Brand } from "@/lib/brand";
import globalsSource from "@/styles/globals.css?raw";

// The contrast bars of docs/design.md section 8, checked on the colours the browser resolves for
// the tokens (it evaluates color-mix, --alpha and the oklch palette), in each theme.
// `contrastFailures` takes the theme class so a palette entry can be run through it too.

type Theme = "light" | "dark";

const THEMES: Theme[] = ["light", "dark"];

const SURFACES = ["background", "surface-canvas", "surface-sunken", "card"];

/** Text: 4.5:1. */
const TEXT = 4.5;
/** Marks and control borders: 3:1. */
const MARK = 3;

interface Pair {
  foreground: string;
  background: string;
  bar: number;
}

function pairs(foregrounds: string[], backgrounds: string[], bar: number): Pair[] {
  return foregrounds.flatMap((foreground) =>
    backgrounds.map((background) => ({ foreground, background, bar })),
  );
}

const PAIRS: Pair[] = [
  ...pairs(["brand-foreground"], ["brand"], TEXT),
  ...pairs(["brand-text", "foreground", "muted-foreground"], SURFACES, TEXT),
  ...pairs(["chip-foreground"], ["card", "background"], TEXT),
  ...pairs(["avatar-foreground"], ["avatar"], TEXT),
  ...pairs(["overdue"], ["card", "background"], TEXT),
  ...pairs(
    ["priority-urgent", "priority-high", "priority-medium", "priority-low"],
    ["background", "card", "surface-sunken"],
    MARK,
  ),
  ...pairs(["brand-ring", "card-border-hover"], SURFACES, MARK),
  // The bars and links of the Gantt chart (docs/design.md section 6.12): to do, in progress and
  // done bars, and the violated link, against the pane.
  ...pairs(["muted-foreground", "brand-ring", "foreground", "success-foreground", "destructive"], ["background"], MARK),
];

// Every token the design guide names in sections 2.1 to 2.4, for the definition check.
const GUIDE_TOKENS = [
  "brand",
  "brand-foreground",
  "brand-text",
  "brand-subtle",
  "brand-ring",
  "surface-canvas",
  "background",
  "surface-sunken",
  "card",
  "popover",
  "border",
  "destructive",
  "overdue",
  "warning",
  "success",
  "info",
  "priority-urgent",
  "priority-high",
  "priority-medium",
  "priority-low",
  "chip-border",
  "chip-foreground",
  "chip-icon",
  "avatar",
  "avatar-foreground",
  "avatar-border",
  "card-border",
  "card-border-hover",
  "lane",
];

interface Rgb {
  r: number;
  g: number;
  b: number;
}

const root = document.documentElement;

let canvasContext: CanvasRenderingContext2D | undefined;

/** Converts any CSS colour the browser can compute (rgb, color(), oklch) to opaque sRGB. */
function toRgb(css: string): Rgb {
  canvasContext ??= document.createElement("canvas").getContext("2d", {
    willReadFrequently: true,
  })!;
  const ctx = canvasContext;
  // An unparseable colour leaves the sentinel in place.
  ctx.fillStyle = "#010203";
  ctx.fillStyle = css;
  ctx.clearRect(0, 0, 1, 1);
  ctx.fillRect(0, 0, 1, 1);
  const [r, g, b, a] = ctx.getImageData(0, 0, 1, 1).data;
  if (r === 1 && g === 2 && b === 3) throw new Error(`Not a colour: ${css}`);
  if (a !== 255) throw new Error(`A measured colour must be opaque, got ${css}`);
  return { r, g, b };
}

function luminance({ r, g, b }: Rgb): number {
  const linear = [r, g, b].map((channel) => {
    const c = channel / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2];
}

/** The WCAG 2.x contrast ratio of two opaque colours. */
function contrastRatio(a: Rgb, b: Rgb): number {
  const [light, dark] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (light + 0.05) / (dark + 0.05);
}

function setTheme(theme: Theme) {
  root.classList.toggle("dark", theme === "dark");
}

function tokenValue(token: string): string {
  return getComputedStyle(root).getPropertyValue(`--${token}`).trim();
}

/**
 * Renders one probe per pair (text colour and background set from the two tokens) and returns a
 * description of every pair below its bar. Empty when the theme in force meets section 8.
 */
async function contrastFailures(pairList: Pair[] = PAIRS): Promise<string[]> {
  const screen = await render(
    <div>
      {pairList.map(({ foreground, background }) => (
        <span
          data-probe={`${foreground} on ${background}`}
          key={`${foreground} on ${background}`}
          style={{ color: `var(--${foreground})`, backgroundColor: `var(--${background})` }}
        >
          Aa
        </span>
      ))}
    </div>,
  );
  const failures: string[] = [];
  for (const { foreground, background, bar } of pairList) {
    const probe = screen.container.querySelector<HTMLElement>(
      `[data-probe="${foreground} on ${background}"]`,
    );
    if (!probe) throw new Error(`No probe for ${foreground} on ${background}`);
    const style = getComputedStyle(probe);
    const ratio = contrastRatio(toRgb(style.color), toRgb(style.backgroundColor));
    if (ratio < bar) {
      failures.push(`${foreground} on ${background}: ${ratio.toFixed(2)}:1, needs ${bar}:1`);
    }
  }
  return failures;
}

/** True when the `selector { … }` block of globals.css declares `--token`. */
function declares(selector: ":root" | ".dark", token: string): boolean {
  const block = new RegExp(`^${selector.replace(".", "\\.")}\\s*\\{([^}]*)\\}`, "m").exec(globalsSource);
  if (!block) throw new Error(`globals.css has no ${selector} block`);
  return new RegExp(`^\\s*--${token}\\s*:`, "m").test(block[1]);
}

/** The declarations of the palette entry's block for a theme in globals.css. */
function entryBlock(brand: Brand, theme: Theme): string {
  const selector =
    theme === "light"
      ? `\\[data-brand="${brand}"\\]`
      : `\\.dark\\[data-brand="${brand}"\\],\\s*\\.dark \\[data-brand="${brand}"\\]`;
  const block = new RegExp(`^${selector}\\s*\\{([^}]*)\\}`, "m").exec(globalsSource);
  if (!block) throw new Error(`globals.css has no ${theme} block for ${brand}`);
  return block[1];
}

const BRAND_TOKENS = ["brand", "brand-foreground", "brand-text", "brand-subtle", "brand-ring"];

afterEach(async () => {
  await cleanup();
  root.className = "";
  root.removeAttribute("data-brand");
  root.removeAttribute("style");
});

describe("design tokens", () => {
  it("defines every guide token in :root and in .dark", () => {
    const missing = GUIDE_TOKENS.filter(
      (token) => !declares(":root", token) || !declares(".dark", token),
    );
    expect(missing).toEqual([]);
  });

  it.each(THEMES)("resolves the brand colour to the logo teal in the %s theme", (theme) => {
    setTheme(theme);
    expect(toRgb(tokenValue("brand"))).toEqual({ r: 0x14, g: 0xb8, b: 0xa6 });
    expect(toRgb(tokenValue("brand-foreground"))).toEqual({ r: 0x26, g: 0x26, b: 0x26 });
  });

  it.each(THEMES)("sets the coss primary and ring tokens from the brand in the %s theme", (theme) => {
    setTheme(theme);
    const sameColour = (a: string, b: string) => expect(toRgb(tokenValue(a))).toEqual(toRgb(tokenValue(b)));
    sameColour("primary", "brand");
    sameColour("primary-foreground", "brand-foreground");
    sameColour("ring", "brand-ring");
    sameColour("sidebar-primary", "brand");
    sameColour("sidebar-primary-foreground", "brand-foreground");
    sameColour("sidebar-ring", "brand-ring");
    sameColour("sidebar", "surface-canvas");
    sameColour("lane", "surface-sunken");
  });

  it.each(THEMES)("meets the contrast bars of the design guide in the %s theme", async (theme) => {
    setTheme(theme);
    expect(await contrastFailures()).toEqual([]);
  });

  it("fails a pair that is below its bar", async () => {
    setTheme("light");
    root.style.setProperty("--brand-text", "#5eead4");
    try {
      const failures = await contrastFailures();
      expect(failures.some((failure) => failure.startsWith("brand-text on background"))).toBe(true);
    } finally {
      root.style.removeProperty("--brand-text");
    }
  });
});

describe("brand palette", () => {
  const entries = BRANDS.flatMap((brand) => THEMES.map((theme) => [brand, theme] as const));

  it.each(entries)("declares all five brand tokens for %s in the %s theme", (brand, theme) => {
    const block = entryBlock(brand, theme);
    const missing = BRAND_TOKENS.filter((token) => !new RegExp(`^\\s*--${token}\\s*:`, "m").test(block));
    expect(missing).toEqual([]);
  });

  it.each(entries)("meets the contrast bars of the design guide with %s in the %s theme", async (brand, theme) => {
    setTheme(theme);
    applyBrand(brand);
    expect(await contrastFailures()).toEqual([]);
  });

  it.each(entries)("makes the coss primary and ring tokens follow %s in the %s theme", (brand, theme) => {
    setTheme(theme);
    applyBrand(brand);
    const sameColour = (a: string, b: string) => expect(toRgb(tokenValue(a))).toEqual(toRgb(tokenValue(b)));
    sameColour("primary", "brand");
    sameColour("primary-foreground", "brand-foreground");
    sameColour("ring", "brand-ring");
    sameColour("sidebar-primary", "brand");
    sameColour("sidebar-ring", "brand-ring");
  });

  it.each(THEMES)("gives the entries of the palette different brand colours in the %s theme", (theme) => {
    setTheme(theme);
    const colours = BRANDS.map((brand) => {
      applyBrand(brand);
      const { r, g, b } = toRgb(tokenValue("brand"));
      return `${r},${g},${b}`;
    });
    expect(new Set(colours).size).toBe(BRANDS.length);
  });

  it.each(THEMES)("keeps the default entry equal to the :root set in the %s theme", (theme) => {
    setTheme(theme);
    const resolved = () => BRAND_TOKENS.map((token) => toRgb(tokenValue(token)));
    root.removeAttribute("data-brand");
    const withoutAttribute = resolved();
    root.setAttribute("data-brand", DEFAULT_BRAND);
    expect(resolved()).toEqual(withoutAttribute);
  });

  it("gives Graphite the neutral primary the app had before the brand tokens", () => {
    applyBrand("graphite");
    setTheme("light");
    expect(toRgb(tokenValue("primary"))).toEqual(toRgb("#262626"));
    expect(toRgb(tokenValue("primary-foreground"))).toEqual(toRgb("#fafafa"));
    setTheme("dark");
    expect(toRgb(tokenValue("primary"))).toEqual(toRgb("#f5f5f5"));
    expect(toRgb(tokenValue("primary-foreground"))).toEqual(toRgb("#262626"));
  });

  it("fails a palette entry that is below a bar", async () => {
    setTheme("light");
    applyBrand("amber");
    root.style.setProperty("--brand-foreground", "#fcd34d");
    const failures = await contrastFailures();
    expect(failures.some((failure) => failure.startsWith("brand-foreground on brand"))).toBe(true);
  });
});

describe("theme entries", () => {
  it("generates the type sizes of the design guide", async () => {
    const screen = await render(
      <div>
        <span className="text-meta">m</span>
        <span className="text-xs">s</span>
        <span className="text-ui">u</span>
        <span className="text-sm">b</span>
        <span className="text-title">t</span>
        <span className="text-item-title">i</span>
      </div>,
    );
    const sizes = Array.from(screen.container.querySelectorAll("span")).map((span) => {
      const style = getComputedStyle(span);
      return `${style.fontSize} / ${style.lineHeight}`;
    });
    expect(sizes).toEqual([
      "11px / 16px",
      "12px / 16px",
      "13px / 20px",
      "14px / 22px",
      "15px / 20px",
      "20px / 28px",
    ]);
  });

  it("generates the radii of the design guide", async () => {
    const screen = await render(
      <div>
        <span className="rounded-control">c</span>
        <span className="rounded-card">c</span>
        <span className="rounded-popup">p</span>
        <span className="rounded-lane">l</span>
      </div>,
    );
    const radii = Array.from(screen.container.querySelectorAll("span")).map(
      (span) => getComputedStyle(span).borderTopLeftRadius,
    );
    expect(radii).toEqual(["6px", "8px", "10px", "12px"]);
  });

  it("defines the motion tokens and a reduced-motion rule", () => {
    expect(tokenValue("motion-fast")).toBe("120ms");
    expect(tokenValue("motion-base")).toBe("180ms");
    expect(tokenValue("ease-out-keel")).toBe("cubic-bezier(0.5, 1, 0.89, 1)");
    const reduced = Array.from(document.styleSheets).some((sheet) =>
      Array.from(sheet.cssRules).some(
        (rule) => rule instanceof CSSMediaRule && rule.conditionText.includes("prefers-reduced-motion"),
      ),
    );
    expect(reduced).toBe(true);
  });
});
