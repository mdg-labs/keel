import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  applyBrand,
  BRAND_LABELS,
  BRAND_STORAGE_KEY,
  BRANDS,
  DEFAULT_BRAND,
  isBrand,
  readStoredBrand,
  storeBrand,
} from "@/lib/brand";

// This file runs in Node: the storage and the root element are fakes.
let stored: Map<string, string>;
let failures: { get: boolean; set: boolean };

beforeEach(() => {
  stored = new Map();
  failures = { get: false, set: false };
  vi.stubGlobal("window", {
    localStorage: {
      getItem(key: string) {
        if (failures.get) throw new Error("Access denied");
        return stored.get(key) ?? null;
      },
      setItem(key: string, value: string) {
        if (failures.set) throw new Error("Quota exceeded");
        stored.set(key, value);
      },
    },
  });
});

afterEach(() => {
  vi.unstubAllGlobals();
});

function fakeRoot() {
  const attributes = new Map<string, string>();
  const root = {
    setAttribute: (name: string, value: string) => void attributes.set(name, value),
    removeAttribute: (name: string) => void attributes.delete(name),
  } as unknown as HTMLElement;
  return { root, attributes };
}

describe("the palette", () => {
  it("has exactly the eight entries of the design guide, Keel teal first and the default", () => {
    expect(BRANDS.map((name) => BRAND_LABELS[name])).toEqual([
      "Keel teal",
      "Graphite",
      "Blue",
      "Indigo",
      "Violet",
      "Rose",
      "Amber",
      "Green",
    ]);
    expect(DEFAULT_BRAND).toBe("teal");
    expect(BRANDS[0]).toBe(DEFAULT_BRAND);
  });

  it("recognises palette names only", () => {
    expect(BRANDS.every(isBrand)).toBe(true);
    expect(isBrand("magenta")).toBe(false);
    expect(isBrand(null)).toBe(false);
  });
});

describe("the stored brand colour", () => {
  it("is Keel teal when nothing is stored", () => {
    expect(readStoredBrand()).toBe("teal");
  });

  it("is the stored palette name", () => {
    stored.set(BRAND_STORAGE_KEY, "violet");
    expect(readStoredBrand()).toBe("violet");
  });

  it("falls back to Keel teal for a value that is not a palette name", () => {
    stored.set(BRAND_STORAGE_KEY, "magenta");
    expect(readStoredBrand()).toBe("teal");
  });

  it("falls back to Keel teal when storage cannot be read", () => {
    failures.get = true;
    expect(readStoredBrand()).toBe("teal");
  });

  it("is stored under keel.brand and reports a failure to store", () => {
    expect(storeBrand("rose")).toBe(true);
    expect(stored.get("keel.brand")).toBe("rose");

    failures.set = true;
    expect(storeBrand("blue")).toBe(false);
  });
});

describe("applying a brand colour", () => {
  it("sets data-brand on the root element, and removes it for Keel teal", () => {
    const { root, attributes } = fakeRoot();
    applyBrand("amber", root);
    expect(attributes.get("data-brand")).toBe("amber");
    applyBrand("teal", root);
    expect(attributes.has("data-brand")).toBe(false);
  });
});
