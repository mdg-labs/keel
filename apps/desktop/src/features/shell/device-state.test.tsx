import { beforeEach, describe, expect, it } from "vitest";
import {
  forgetLastView,
  LAST_VIEWS_KEY,
  MAX_RECENT_ITEMS,
  readLastView,
  readRecentItems,
  RECENT_ITEMS_KEY,
  type RecentItem,
  storeLastView,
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

describe("the last saved view of a project", () => {
  it("reads none when nothing is stored", () => {
    expect(readLastView("p1")).toBeNull();
  });

  it("keeps one view for each project", () => {
    storeLastView("p1", "v1");
    storeLastView("p2", "v2");
    storeLastView("p1", "v3");
    expect(readLastView("p1")).toBe("v3");
    expect(readLastView("p2")).toBe("v2");
  });

  it("is dropped for a project, and for a given view only when it is that one", () => {
    storeLastView("p1", "v1");
    storeLastView("p2", "v2");
    forgetLastView("p1", "v9");
    expect(readLastView("p1")).toBe("v1");
    forgetLastView("p1", "v1");
    expect(readLastView("p1")).toBeNull();
    forgetLastView("p2");
    expect(readLastView("p2")).toBeNull();
  });

  it("reads none of a value of another shape, and keeps the valid entries of a mixed one", () => {
    for (const stored of ["not json", "[]", "null", '{"p1":3}', '{"p1":""}']) {
      window.localStorage.setItem(LAST_VIEWS_KEY, stored);
      expect(readLastView("p1")).toBeNull();
    }
    window.localStorage.setItem(LAST_VIEWS_KEY, '{"p1":"v1","p2":7}');
    expect(readLastView("p1")).toBe("v1");
    expect(readLastView("p2")).toBeNull();
  });
});
