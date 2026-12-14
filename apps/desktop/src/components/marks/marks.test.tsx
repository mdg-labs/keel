import "@/styles/globals.css";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { page } from "vitest/browser";
import { cleanup, render } from "vitest-browser-react";
import type { Priority, StatusCategory } from "@/lib/bindings.gen";
import {
  Avatar,
  AvatarStack,
  Chip,
  ChipButton,
  Count,
  ItemKey,
  KindIcon,
  PriorityMark,
  ShortcutHint,
  StatusMark,
} from ".";

const root = document.documentElement;

type Theme = "light" | "dark";

const THEMES: Theme[] = ["light", "dark"];

/** The colour the browser resolves for a token in the current theme. */
function token(name: string): string {
  const probe = document.createElement("span");
  probe.style.color = `var(--${name})`;
  document.body.append(probe);
  const { color } = getComputedStyle(probe);
  probe.remove();
  return color;
}

function sizeOf(element: Element) {
  const { width, height } = element.getBoundingClientRect();
  return { width, height };
}

async function mark(name: string) {
  const locator = page.getByRole("img", { name, exact: true });
  await expect.element(locator).toBeInTheDocument();
  return locator.element();
}

afterEach(async () => {
  await cleanup();
  root.className = "";
});

describe.each(THEMES)("the marks in %s", (theme) => {
  beforeEach(() => {
    root.className = theme === "dark" ? "dark" : "";
  });

  describe("StatusMark", () => {
    const CASES: { category: StatusCategory; parts: string[] }[] = [
      { category: "todo", parts: ["ring"] },
      { category: "in_progress", parts: ["ring", "fill"] },
      { category: "done", parts: ["fill", "check"] },
    ];

    it.each(CASES)("draws $category as $parts, 14 px, in the status's own colour", async ({
      category,
      parts,
    }) => {
      await render(<StatusMark category={category} color="#3b82f6" label="Some status" />);
      const element = await mark("Some status");
      expect(sizeOf(element)).toEqual({ width: 14, height: 14 });
      expect(element.getAttribute("data-category")).toBe(category);
      expect(getComputedStyle(element).color).toBe("rgb(59, 130, 246)");
      expect([...element.querySelectorAll("[data-part]")].map((part) => part.getAttribute("data-part"))).toEqual(
        parts,
      );
    });

    it("tells the three categories apart by shape alone", async () => {
      const shapes = new Set<string>();
      for (const { category } of CASES) {
        await render(<StatusMark category={category} color="#3b82f6" label={category} />);
        const element = await mark(category);
        shapes.add(element.innerHTML);
        await cleanup();
      }
      expect(shapes.size).toBe(3);
    });

    it("draws the check of a done status in the background colour", async () => {
      await render(<StatusMark category="done" color="#22c55e" label="Done" />);
      const element = await mark("Done");
      const check = element.querySelector("[data-part=check]");
      expect(check && getComputedStyle(check).stroke).toBe(token("background"));
    });
  });

  describe("PriorityMark", () => {
    const CASES: { priority: Priority | null; name: string; filled: number; color: string | null }[] = [
      { priority: null, name: "No priority", filled: 0, color: null },
      { priority: "low", name: "Low priority", filled: 1, color: "priority-low" },
      { priority: "medium", name: "Medium priority", filled: 2, color: "priority-medium" },
      { priority: "high", name: "High priority", filled: 3, color: "priority-high" },
      { priority: "urgent", name: "Urgent priority", filled: 4, color: "priority-urgent" },
    ];

    it.each(CASES)("draws $name with $filled filled bar(s), 14 px", async ({
      priority,
      name,
      filled,
      color,
    }) => {
      await render(<PriorityMark priority={priority} />);
      const element = await mark(name);
      expect(sizeOf(element)).toEqual({ width: 14, height: 14 });
      const bars = [...element.querySelectorAll("rect")];
      expect(bars.map((bar) => bar.getAttribute("data-filled"))).toEqual(
        [0, 1, 2, 3].map((index) => String(index < filled)),
      );
      for (const bar of bars) {
        const style = getComputedStyle(bar);
        if (bar.getAttribute("data-filled") === "true") {
          expect(style.fill).toBe(token(color as string));
        } else {
          expect(style.fill).toBe("none");
          expect(style.stroke).toBe(token("muted-foreground"));
        }
      }
    });

    it("takes the accessible name it is given", async () => {
      await render(<PriorityMark label="Priority: High" priority="high" />);
      await mark("Priority: High");
    });

    it("grows each bar taller than the one before", async () => {
      await render(<PriorityMark priority="urgent" />);
      const element = await mark("Urgent priority");
      const heights = [...element.querySelectorAll("rect")].map((bar) => sizeOf(bar).height);
      expect(heights).toEqual([...heights].sort((a, b) => a - b));
      expect(new Set(heights).size).toBe(4);
    });
  });

  describe("Chip", () => {
    it("is 22 px high with a hairline border and 12 px text", async () => {
      await render(<Chip>Apr 2</Chip>);
      const element = page.getByText("Apr 2", { exact: true }).element();
      const style = getComputedStyle(element);
      expect(sizeOf(element).height).toBe(22);
      expect(style.fontSize).toBe("12px");
      expect(style.borderTopWidth).toBe("1px");
      expect(style.borderTopColor).toBe(token("chip-border"));
      expect(style.color).toBe(token("chip-foreground"));
    });

    it("hides its icon from assistive technology and draws it at 12 px", async () => {
      await render(<Chip icon={<svg data-testid="icon" />}>Apr 2</Chip>);
      const icon = page.getByTestId("icon").element();
      expect(sizeOf(icon)).toEqual({ width: 12, height: 12 });
      expect(icon.parentElement?.getAttribute("aria-hidden")).toBe("true");
      expect(getComputedStyle(icon).color).toBe(token("chip-icon"));
    });

    it("uses the overdue colour for the text and the icon of an overdue date", async () => {
      await render(
        <Chip icon={<svg data-testid="icon" />} overdue>
          Mar 1
        </Chip>,
      );
      expect(getComputedStyle(page.getByText("Mar 1", { exact: true }).element()).color).toBe(
        token("overdue"),
      );
      expect(getComputedStyle(page.getByTestId("icon").element()).color).toBe(token("overdue"));
    });

    it("is a button of the same size whose pointer target is 28 px high", async () => {
      await render(<ChipButton>Apr 2</ChipButton>);
      const element = page.getByRole("button", { name: "Apr 2" }).element();
      expect(sizeOf(element).height).toBe(22);
      expect(getComputedStyle(element).borderTopColor).toBe(token("chip-border"));
      expect(getComputedStyle(element, "::after").height).toBe("28px");
    });
  });

  describe("ItemKey", () => {
    it("is mono, 11 px, muted and never wraps", async () => {
      await render(<ItemKey>KEEL-12</ItemKey>);
      const style = getComputedStyle(page.getByText("KEEL-12", { exact: true }).element());
      expect(style.fontFamily).toContain("Geist Mono");
      expect(style.fontSize).toBe("11px");
      expect(style.whiteSpace).toBe("nowrap");
      expect(style.color).toBe(token("muted-foreground"));
    });
  });

  describe("KindIcon", () => {
    it.each([
      ["epic", "Epic"],
      ["task", "Task"],
      ["subtask", "Subtask"],
    ] as const)("shows %s as a muted 14 px icon named %s", async (kind, name) => {
      await render(<KindIcon kind={kind} />);
      const element = await mark(name);
      expect(sizeOf(element)).toEqual({ width: 14, height: 14 });
      expect(getComputedStyle(element).color).toBe(token("muted-foreground"));
    });

    it("draws a different icon for each kind", async () => {
      const drawings = new Set<string>();
      for (const kind of ["epic", "task", "subtask"] as const) {
        await render(<KindIcon kind={kind} />);
        drawings.add((await mark({ epic: "Epic", task: "Task", subtask: "Subtask" }[kind])).innerHTML);
        await cleanup();
      }
      expect(drawings.size).toBe(3);
    });
  });

  describe("Avatar", () => {
    it("shows the initials in 20 px by default and in 24 px when large", async () => {
      await render(
        <>
          <Avatar person={{ id: "u1", name: "Ada Lovelace" }} />
          <Avatar person={{ id: "u2", name: "Bob" }} size="large" />
        </>,
      );
      const small = await mark("Ada Lovelace");
      const large = await mark("Bob");
      expect(sizeOf(small)).toEqual({ width: 20, height: 20 });
      expect(sizeOf(large)).toEqual({ width: 24, height: 24 });
      expect(small.textContent).toBe("AL");
      expect(large.textContent).toBe("B");
      const style = getComputedStyle(small);
      expect(style.borderTopColor).toBe(token("avatar-border"));
      expect(style.color).toBe(token("avatar-foreground"));
      expect(style.fontSize).toBe("11px");
      const fallback = small.querySelector("[data-slot=avatar-fallback]");
      expect(fallback && getComputedStyle(fallback).backgroundColor).toBe(token("avatar"));
    });

    it("shows the initials it is given instead of those of the name", async () => {
      await render(<Avatar person={{ id: "u3", name: "deleted person", initials: "?" }} />);
      expect((await mark("deleted person")).textContent).toBe("?");
    });
  });

  describe("AvatarStack", () => {
    const people = (count: number) =>
      Array.from({ length: count }, (_, index) => ({
        id: `u${index}`,
        name: `Person ${String.fromCharCode(65 + index)}`,
      }));

    it("shows a dashed empty avatar for nobody", async () => {
      await render(<AvatarStack people={[]} />);
      const element = await mark("No one assigned");
      expect(sizeOf(element)).toEqual({ width: 20, height: 20 });
      expect(getComputedStyle(element).borderTopStyle).toBe("dashed");
    });

    it.each([1, 2, 3])("shows %i people one by one", async (count) => {
      await render(<AvatarStack people={people(count)} />);
      expect(page.getByRole("img").elements()).toHaveLength(count);
      expect(page.getByRole("img", { name: /more$/ }).elements()).toHaveLength(0);
    });

    it("collapses more than three into three avatars and +n", async () => {
      await render(<AvatarStack people={people(5)} />);
      await mark("Person A");
      await mark("Person B");
      await mark("Person C");
      expect(page.getByRole("img", { name: "Person D" }).elements()).toHaveLength(0);
      const more = await mark("2 more");
      expect(more.textContent).toBe("+2");
      expect(page.getByRole("img").elements()).toHaveLength(4);
    });

    it("sizes the avatars of a large stack at 24 px", async () => {
      await render(<AvatarStack people={people(2)} size="large" />);
      expect(sizeOf(await mark("Person A"))).toEqual({ width: 24, height: 24 });
    });
  });

  describe("Count", () => {
    it("is 12 px, muted and tabular", async () => {
      await render(<Count>12</Count>);
      const style = getComputedStyle(page.getByText("12", { exact: true }).element());
      expect(style.fontSize).toBe("12px");
      expect(style.color).toBe(token("muted-foreground"));
      expect(style.fontVariantNumeric).toContain("tabular-nums");
    });
  });

  describe("ShortcutHint", () => {
    it("is the coss Kbd, muted, in 11 px", async () => {
      await render(<ShortcutHint>N</ShortcutHint>);
      const element = page.getByText("N", { exact: true }).element();
      const style = getComputedStyle(element);
      expect(element.tagName).toBe("KBD");
      expect(element.getAttribute("data-slot")).toBe("shortcut-hint");
      expect(style.fontSize).toBe("11px");
      expect(style.color).toBe(token("muted-foreground"));
    });
  });
});

describe("the marks in the source", () => {
  it("use no hex colour, Tailwind palette colour or text size outside the guide", async () => {
    const sources = import.meta.glob("./*.{ts,tsx}", { query: "?raw", import: "default", eager: true });
    for (const [file, source] of Object.entries(sources)) {
      if (file.endsWith(".test.tsx")) continue;
      expect(source, file).not.toMatch(/#[0-9a-fA-F]{3,8}\b/);
      expect(source, file).not.toMatch(
        /\b(?:bg|text|border|fill|stroke|ring)-(?:red|orange|amber|yellow|lime|green|emerald|teal|cyan|sky|blue|indigo|violet|purple|fuchsia|pink|rose|slate|gray|zinc|neutral|stone)-\d/,
      );
      expect(source, file).not.toMatch(/\btext-(?:\[\d|sm\b|base\b|lg\b|xl\b|\dxl\b)/);
    }
  });
});
