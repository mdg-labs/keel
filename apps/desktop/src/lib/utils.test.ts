import { describe, expect, it } from "vitest";
import { twMerge } from "tailwind-merge";
import { cn } from "@/lib/utils";

const RADII = ["rounded-control", "rounded-card", "rounded-popup", "rounded-lane"];
const BUILT_IN_RADII = ["rounded-full", "rounded-none", "rounded-md"];

const ROLES = ["text-meta", "text-ui", "text-title", "text-item-title"];

describe("cn", () => {
  it.each(ROLES)("keeps %s and a text colour, in either order", (role) => {
    expect(cn("text-muted-foreground", role)).toBe(`text-muted-foreground ${role}`);
    expect(cn(role, "text-muted-foreground")).toBe(`${role} text-muted-foreground`);
  });

  it("lets a later type role replace an earlier one", () => {
    expect(cn("text-ui", "text-meta")).toBe("text-meta");
    expect(cn("text-item-title", "text-title")).toBe("text-title");
  });

  it("lets a later Tailwind size replace a type role, and the reverse", () => {
    expect(cn("text-meta", "text-sm")).toBe("text-sm");
    expect(cn("text-sm", "text-meta")).toBe("text-meta");
  });

  it("lets a later colour replace an earlier colour and keeps the type role", () => {
    expect(cn("text-meta text-muted-foreground", "text-foreground")).toBe("text-meta text-foreground");
  });

  it("keeps a type role with a line height set after the slash", () => {
    expect(cn("text-avatar-foreground", "text-meta/none")).toBe("text-avatar-foreground text-meta/none");
  });

  it("treats a type role like a Tailwind size for line height: a later size drops an earlier leading class, a later one is kept", () => {
    expect(cn("leading-4", "text-meta")).toBe("text-meta");
    expect(cn("leading-4", "text-sm")).toBe("text-sm");
    expect(cn("text-meta", "leading-5")).toBe("text-meta leading-5");
  });

  it.each(RADII)("lets a later guide radius replace %s", (radius) => {
    for (const other of RADII) {
      expect(cn(radius, other)).toBe(other);
    }
  });

  it.each(BUILT_IN_RADII)("lets a later guide radius replace %s, and the reverse", (built) => {
    for (const radius of RADII) {
      expect(cn(built, radius)).toBe(radius);
      expect(cn(radius, built)).toBe(built);
    }
  });

  it("keeps a corner-specific radius next to a guide radius", () => {
    expect(cn("rounded-card", "rounded-t-none")).toBe("rounded-card rounded-t-none");
    expect(cn("rounded-t-none", "rounded-card")).toBe("rounded-card");
  });

  it("is what the default tailwind-merge gets wrong", () => {
    expect(twMerge("text-muted-foreground text-meta")).toBe("text-meta");
    expect(twMerge("rounded-card rounded-control")).toBe("rounded-card rounded-control");
  });
});
