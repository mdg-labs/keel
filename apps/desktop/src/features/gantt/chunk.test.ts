// The Gantt view is a chunk of its own (ADR-0010: DHTMLX is about 336 KB gzipped). The chunk is
// made by one dynamic import, so no module the project page loads at start may import the library
// or the modules that do.
import { describe, expect, it } from "vitest";
import controls from "./gantt-controls.tsx?raw";
import lazyGantt from "./lazy-gantt.tsx?raw";
import search from "./gantt-search.ts?raw";
import skeleton from "./gantt-skeleton.tsx?raw";
import project from "@/routes/project.tsx?raw";

/** The modules that are in the chunk: they import DHTMLX, or are imported only to draw the chart. */
const CHUNKED = ["dhtmlx-gantt", "./gantt-view", "./mount", "./config", "./data", "./use-gantt-items", "@/features/gantt/gantt-view", "@/features/gantt/mount"];

/** The specifiers a module imports as values (`import type` is erased by the build). */
function valueImports(source: string): string[] {
  return [...source.matchAll(/^import\s+(?!type\b)[^;]*?from\s+["']([^"']+)["']/gm)].map((match) => match[1] as string);
}

describe("the chunk of the Gantt view", () => {
  it("is loaded by a dynamic import, from the one module that holds the lazy view", () => {
    expect(lazyGantt).toContain('import("./gantt-view")');
    expect(project).toContain("@/features/gantt/lazy-gantt");
  });

  it("is not imported as a value by what the project page loads at start", () => {
    for (const [name, source] of Object.entries({ project, lazyGantt, controls, search, skeleton })) {
      const leaked = valueImports(source).filter((specifier) => CHUNKED.includes(specifier));
      expect(leaked, name).toEqual([]);
    }
  });
});
