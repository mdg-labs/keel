import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { cleanup, render } from "vitest-browser-react";
import { node, person } from "@/test/mock-core";
import type { ItemRow_Serialize, Priority, StatusCategory } from "@/lib/bindings.gen";
import { ItemCard } from "./card";

const root = document.documentElement;

type Theme = "light" | "dark";

const THEMES: Theme[] = ["light", "dark"];

const PRIORITIES: Priority[] = ["low", "medium", "high", "urgent"];

type Rgba = { r: number; g: number; b: number; a: number };

const TRANSPARENT: Rgba = { r: 0, g: 0, b: 0, a: 0 };

const WHITE: Rgba = { r: 255, g: 255, b: 255, a: 1 };

const canvas = document.createElement("canvas");
canvas.width = 1;
canvas.height = 1;
const context = (() => {
  const drawing = canvas.getContext("2d", { willReadFrequently: true });
  if (!drawing) throw new Error("the browser has no 2d canvas");
  return drawing;
})();

/** A computed colour in any syntax the browser resolves (rgb, oklch, color-mix) as sRGB. */
function parse(css: string): Rgba {
  context.clearRect(0, 0, 1, 1);
  context.fillStyle = "#000000";
  context.fillStyle = css;
  context.fillRect(0, 0, 1, 1);
  const [r, g, b, a] = context.getImageData(0, 0, 1, 1).data;
  return { r, g, b, a: a / 255 };
}

/** `source` painted over `backdrop`. */
function over(source: Rgba, backdrop: Rgba): Rgba {
  const a = source.a + backdrop.a * (1 - source.a);
  if (a === 0) return TRANSPARENT;
  const mix = (s: number, d: number) => (s * source.a + d * backdrop.a * (1 - source.a)) / a;
  return {
    r: mix(source.r, backdrop.r),
    g: mix(source.g, backdrop.g),
    b: mix(source.b, backdrop.b),
    a,
  };
}

/**
 * The colour a pixel of `ink` has once the elements of `chain` (from the root down to the one that
 * draws it) are painted over `backdrop`: backgrounds in order, and the `opacity` of every element
 * applied to everything inside it as the browser does.
 */
function paint(chain: Element[], index: number, backdrop: Rgba, ink: Rgba | null): Rgba {
  if (index === chain.length) return ink ? over(ink, backdrop) : backdrop;
  const style = getComputedStyle(chain[index]);
  const background = parse(style.backgroundColor);
  const opacity = Number(style.opacity);
  if (opacity < 1) {
    const group = paint(chain, index + 1, background, ink);
    return over({ ...group, a: group.a * opacity }, backdrop);
  }
  return paint(chain, index + 1, over(background, backdrop), ink);
}

function chainOf(element: Element): Element[] {
  const chain: Element[] = [];
  for (let current: Element | null = element; current; current = current.parentElement) {
    chain.unshift(current);
  }
  return chain;
}

function luminance({ r, g, b }: Rgba): number {
  const [lr, lg, lb] = [r, g, b].map((channel) => {
    const value = channel / 255;
    return value <= 0.03928 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * lr + 0.7152 * lg + 0.0722 * lb;
}

function ratio(a: Rgba, b: Rgba): number {
  const [light, dark] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (light + 0.05) / (dark + 0.05);
}

type Ink = "color" | "fill" | "stroke" | "borderTopColor";

/** The colour of what `element` draws in `ink`, as the user sees it. */
function seen(element: Element, ink: Ink): Rgba {
  return paint(chainOf(element), 0, WHITE, parse(getComputedStyle(element)[ink]));
}

/** What is behind what `element` draws. */
function behind(element: Element): Rgba {
  return paint(chainOf(element), 0, WHITE, null);
}

/** The contrast of what `element` draws in `ink` against what is behind it. */
function contrast(element: Element, ink: Ink): number {
  return ratio(seen(element, ink), behind(element));
}

const ASSIGNEES = ["a1", "a2", "a3", "a4"].map((id, index) => person(id, `Person ${index + 1}`));

const PEOPLE = new Map(ASSIGNEES.map((assignee) => [assignee.id, assignee]));

function row(overrides: Partial<ReturnType<typeof node>>): ItemRow_Serialize {
  return {
    node: { ...node("i1", "task", "KEEL-2", "Ship the board"), ...overrides },
    shown_status: null,
    shown_parent: null,
    project: "p1",
  };
}

async function card(category: StatusCategory, overrides: Partial<ReturnType<typeof node>> = {}) {
  await render(
    <div className="w-72 bg-background p-4">
      <ItemCard
        category={category}
        onOpen={() => {}}
        people={PEOPLE}
        row={row({ due_date: "2026-03-14", ...overrides })}
        today="2026-12-16"
      />
    </div>,
  );
  const element = document.querySelector('[data-slot="item-card"]');
  if (!element) throw new Error("the card is not drawn");
  return element;
}

function one(within: Element, selector: string): Element {
  const element = within.querySelector(selector);
  if (!element) throw new Error(`no ${selector}`);
  return element;
}

function all(within: Element, selector: string): Element[] {
  const elements = [...within.querySelectorAll(selector)];
  if (elements.length === 0) throw new Error(`no ${selector}`);
  return elements;
}

afterEach(async () => {
  await cleanup();
  root.className = "";
});

describe("the due date of a card", () => {
  it("is relative within a week of today, with the exact date on hover", async () => {
    const element = await card("todo", { due_date: "2026-12-17" });
    const time = one(element, "time");
    expect(time.textContent).toBe("Tomorrow");
    expect(time.getAttribute("datetime")).toBe("2026-12-17");
    expect(time.getAttribute("title")).toBe(new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeZone: "UTC" }).format(Date.UTC(2026, 11, 17)));
  });

  it("is the absolute date beyond a week, and a past day stays overdue whatever the label says", async () => {
    const far = await card("todo", { due_date: "2026-03-14" });
    expect(one(far, "time").textContent).toBe(one(far, "time").getAttribute("title"));
    await cleanup();
    const late = await card("todo", { due_date: "2026-12-13" });
    expect(one(late, "time").textContent).toBe("3 days ago");
    const probe = document.body.appendChild(document.createElement("span"));
    probe.className = "text-overdue";
    const overdue = getComputedStyle(probe).color;
    probe.remove();
    expect(getComputedStyle(one(late, '[data-slot="chip"]')).color).toBe(overdue);
  });
});

describe.each(THEMES)("the card of an item in %s", (theme) => {
  beforeEach(() => {
    root.className = theme === "dark" ? "dark" : "";
  });

  describe.each(PRIORITIES)("a done card with %s priority", (priority) => {
    it("keeps the contrast of its due date, assignees and priority mark", async () => {
      const element = await card("done", {
        assignees: ASSIGNEES.map((assignee) => assignee.id),
        priority,
      });
      expect(contrast(one(element, "time"), "color")).toBeGreaterThanOrEqual(4.5);
      expect(contrast(one(element, '[data-slot="chip"] svg'), "stroke")).toBeGreaterThanOrEqual(3);
      const initials = all(
        element,
        '[data-slot="avatar-mark"] [data-slot="avatar-fallback"], [data-slot="avatar-more"] [data-slot="avatar-fallback"]',
      );
      expect(initials).toHaveLength(4);
      for (const fallback of initials) {
        expect(contrast(fallback, "color")).toBeGreaterThanOrEqual(4.5);
      }
      const bars = all(element, '[data-slot="priority-mark"] rect');
      expect(bars).toHaveLength(4);
      for (const bar of bars) {
        const filled = bar.getAttribute("data-filled") === "true";
        expect(contrast(bar, filled ? "fill" : "stroke")).toBeGreaterThanOrEqual(3);
      }
    });
  });

  it("keeps the contrast of the empty avatar of a done card", async () => {
    const element = await card("done");
    expect(contrast(one(element, '[data-slot="avatar-empty"]'), "borderTopColor")).toBeGreaterThanOrEqual(3);
  });

  it("is dimmed without an opacity on a card, its text or its marks", async () => {
    const element = await card("done", {
      assignees: ASSIGNEES.map((assignee) => assignee.id),
      priority: "urgent",
    });
    const drawn = [element, ...element.querySelectorAll("*")];
    for (const part of drawn) {
      expect(getComputedStyle(part).opacity, part.outerHTML.slice(0, 80)).toBe("1");
    }
    for (let ancestor = element.parentElement; ancestor; ancestor = ancestor.parentElement) {
      expect(getComputedStyle(ancestor).opacity).toBe("1");
    }
  });

  it("is still dimmed next to a card that is not done", async () => {
    const overrides = { assignees: ["a1"], priority: "high" as const };
    const done = await card("done", overrides);
    const doneColours = {
      date: seen(one(done, "time"), "color"),
      icon: seen(one(done, '[data-slot="chip"] svg'), "stroke"),
      initials: seen(one(done, '[data-slot="avatar-fallback"]'), "color"),
      avatar: behind(one(done, '[data-slot="avatar-fallback"]')),
      mark: seen(one(done, '[data-slot="priority-mark"] [data-filled="true"]'), "fill"),
      title: seen(one(done, "button"), "color"),
    };
    await cleanup();
    const open = await card("in_progress", overrides);
    const openColours = {
      date: seen(one(open, "time"), "color"),
      icon: seen(one(open, '[data-slot="chip"] svg'), "stroke"),
      initials: seen(one(open, '[data-slot="avatar-fallback"]'), "color"),
      avatar: behind(one(open, '[data-slot="avatar-fallback"]')),
      mark: seen(one(open, '[data-slot="priority-mark"] [data-filled="true"]'), "fill"),
      title: seen(one(open, "button"), "color"),
    };
    for (const part of Object.keys(doneColours) as (keyof typeof doneColours)[]) {
      expect(doneColours[part], part).not.toEqual(openColours[part]);
    }
  });
});

describe("the measure", () => {
  it("applies the opacity of an element to what it draws", async () => {
    root.className = "";
    await render(
      <div style={{ background: "rgb(255, 255, 255)" }}>
        <p data-testid="text" style={{ color: "rgb(0, 0, 0)", opacity: 0.5 }}>
          Faint
        </p>
      </div>,
    );
    const text = one(document.body, '[data-testid="text"]');
    const colour = seen(text, "color");
    expect(Math.round(colour.r)).toBeGreaterThanOrEqual(127);
    expect(Math.round(colour.r)).toBeLessThanOrEqual(128);
    expect(contrast(text, "color")).toBeLessThan(4.5);
  });
});
