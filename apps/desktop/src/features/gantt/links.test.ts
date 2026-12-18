import { describe, expect, it } from "vitest";
import type { DependencyRow_Serialize } from "@/lib/bindings.gen";
import { dependency } from "@/features/item-detail/dependencies/test-seed";
import { node } from "@/test/mock-core";
import { type GanttLink, linksOf, linkText, pairText, sameLink } from "./links";

const link = (over: Partial<GanttLink> = {}): GanttLink => ({
  id: "d1",
  from: "a",
  to: "b",
  fromKey: "KEEL-1",
  toKey: "KEEL-2",
  violated: false,
  ...over,
});

describe("what a link says", () => {
  it("names a violated link by why it is, and a kept one by what it joins", () => {
    expect(linkText(link({ violated: true }))).toBe("KEEL-2 starts before KEEL-1 is due");
    expect(linkText(link())).toBe("KEEL-2 waits for KEEL-1");
    expect(linkText(link({ violated: true, fromKey: null, toKey: null }))).toBe("The item starts before the item is due");
  });

  it("says what a toast tells of a dependency, with a word for an item the core could not read", () => {
    expect(pairText(link(), "waits for")).toBe("KEEL-2 waits for KEEL-1");
    expect(pairText(link(), "no longer waits for")).toBe("KEEL-2 no longer waits for KEEL-1");
    expect(pairText(link({ toKey: null, fromKey: null }), "no longer waits for")).toBe(
      "An unavailable item no longer waits for an unavailable item",
    );
  });
});

describe("the links of the dependencies", () => {
  const row = (id: string, state: DependencyRow_Serialize["state"], ends = true): DependencyRow_Serialize => ({
    dependency: dependency(id, "a", "b"),
    predecessor: ends ? node("a", "task", "KEEL-1", "A") : null,
    successor: ends ? node("b", "task", "KEEL-2", "B") : null,
    state,
  });

  it("takes the pair, the keys and whether the dates violate the dependency, in the core's order", () => {
    expect(linksOf([row("d1", "kept"), row("d2", "violated"), row("d3", "unscheduled", false)])).toEqual([
      link({ id: "d1" }),
      link({ id: "d2", violated: true }),
      link({ id: "d3", fromKey: null, toKey: null }),
    ]);
  });

  it("tells a link that is drawn differently from one that is not", () => {
    expect(sameLink(link(), link())).toBe(true);
    expect(sameLink(link(), link({ violated: true }))).toBe(false);
    expect(sameLink(link(), link({ from: "c" }))).toBe(false);
    expect(sameLink(link(), link({ to: "c" }))).toBe(false);
    expect(sameLink(link(), link({ fromKey: "KEEL-9" }))).toBe(false);
    expect(sameLink(link(), link({ toKey: "KEEL-9" }))).toBe(false);
  });
});
