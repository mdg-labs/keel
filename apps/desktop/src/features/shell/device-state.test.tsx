import { beforeEach, describe, expect, it } from "vitest";
import {
  MAX_RECENT_ITEMS,
  readRecentItems,
  RECENT_ITEMS_KEY,
  type RecentItem,
  storeRecentItem,
} from "./device-state";

function recent(n: number): RecentItem {
  return { id: `i${n}`, key: `KEEL-${n}`, title: `Item ${n}`, kind: "task" };
}

beforeEach(() => {
  window.localStorage.clear();
});

describe("the recent items", () => {
  it("reads none when nothing is stored", () => {
    expect(readRecentItems("w1")).toEqual([]);
  });

  it("puts the latest first and moves an item opened again to the front", () => {
    storeRecentItem("w1", recent(1));
    storeRecentItem("w1", recent(2));
    storeRecentItem("w1", recent(1));
    expect(readRecentItems("w1").map((item) => item.id)).toEqual(["i1", "i2"]);
  });

  it("keeps the most recent ones only", () => {
    for (let n = 1; n <= MAX_RECENT_ITEMS + 2; n++) storeRecentItem("w1", recent(n));
    const kept = readRecentItems("w1");
    expect(kept).toHaveLength(MAX_RECENT_ITEMS);
    expect(kept[0]?.id).toBe(`i${MAX_RECENT_ITEMS + 2}`);
  });

  it("keeps the items of each workspace apart", () => {
    storeRecentItem("w1", recent(1));
    storeRecentItem("w2", recent(2));
    expect(readRecentItems("w1").map((item) => item.id)).toEqual(["i1"]);
    expect(readRecentItems("w2").map((item) => item.id)).toEqual(["i2"]);
  });

  it("reads none of a value of another shape, and keeps the valid entries of a mixed list", () => {
    for (const stored of ["not json", "[]", "null", '{"w1":"x"}', '{"w1":[{"id":1}]}']) {
      window.localStorage.setItem(RECENT_ITEMS_KEY, stored);
      expect(readRecentItems("w1")).toEqual([]);
    }
    window.localStorage.setItem(
      RECENT_ITEMS_KEY,
      JSON.stringify({ w1: [recent(1), { id: "x", key: "K-1", title: "T", kind: "project" }, recent(2)] }),
    );
    expect(readRecentItems("w1").map((item) => item.id)).toEqual(["i1", "i2"]);
  });
});
