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

/** `source` without its comments; strings are kept whole, so a `//` inside one does not start a comment. */
function withoutComments(source: string): string {
  let out = "";
  for (let at = 0; at < source.length; ) {
    const char = source[at] as string;
    if (char === '"' || char === "'" || char === "`") {
      let end = at + 1;
      while (end < source.length && source[end] !== char) end += source[end] === "\\" ? 2 : 1;
      out += source.slice(at, end + 1);
      at = end + 1;
    } else if (source.startsWith("//", at)) {
      while (at < source.length && source[at] !== "\n") at += 1;
    } else if (source.startsWith("/*", at)) {
      const end = source.indexOf("*/", at + 2);
      at = end < 0 ? source.length : end + 2;
    } else {
      out += char;
      at += 1;
    }
  }
  return out;
}

const SPECIFIER = `["']([^"']+)["']`;
const STATEMENTS = [
  // import "x"
  new RegExp(`^\\s*import\\s*${SPECIFIER}`, "gm"),
  // import a from "x", import { a } from "x", import * as a from "x", over any number of lines
  new RegExp(`^\\s*import\\s+(?!type\\b)[^;"']*?\\bfrom\\s*${SPECIFIER}`, "gm"),
  // export * from "x", export * as a from "x", export { a } from "x", over any number of lines
  new RegExp(`^\\s*export\\s+(?!type\\b)(?:\\*(?:\\s+as\\s+[\\w$]+)?|\\{[^}]*\\})\\s*from\\s*${SPECIFIER}`, "gm"),
];

/**
 * The specifiers a module loads when it is loaded: the ones it imports for their effect or as
 * values, and the ones it re-exports. `import type`, `export type` and `import()` load nothing at
 * start (the build erases the first two; the last is the lazy chunk).
 */
function staticImports(source: string): string[] {
  const code = withoutComments(source);
  return STATEMENTS.flatMap((statement) => [...code.matchAll(statement)].map((match) => match[1] as string));
}

describe("the static imports of a module", () => {
  it("are its value imports, its imports for their effect and its re-exports, over any number of lines", () => {
    const source = [
      'import { a } from "./value-named";',
      'import b from "./value-default";',
      'import * as c from "./value-namespace";',
      'import "./effect";',
      "import {",
      "  d,",
      "  e,",
      '} from "./value-multiline";',
      'export * from "./reexport-all";',
      'export * as f from "./reexport-namespace";',
      'export { g } from "./reexport-named";',
      "export {",
      "  h,",
      '} from "./reexport-multiline";',
    ].join("\n");
    expect(staticImports(source).sort()).toEqual(
      [
        "./effect",
        "./reexport-all",
        "./reexport-multiline",
        "./reexport-named",
        "./reexport-namespace",
        "./value-default",
        "./value-multiline",
        "./value-named",
        "./value-namespace",
      ].sort(),
    );
  });

  it("leave out what loads nothing at start: type-only statements, dynamic imports, comments and what a string holds", () => {
    const source = [
      'import type { A } from "./type-import";',
      'export type { B } from "./type-export";',
      'export type * from "./type-all";',
      "export const c = 1;",
      'const lazy = () => import("./dynamic");',
      '// import "./line-comment";',
      '/* import { d } from "./block-comment"; */',
      "/**",
      ' * import "./doc-comment";',
      " */",
      'const url = "https://example.com/x"; // import "./after-string";',
      'const text = "import ./not-a-statement";',
    ].join("\n");
    expect(staticImports(source)).toEqual([]);
  });
});

describe("the chunk of the Gantt view", () => {
  it("is loaded by a dynamic import, from the one module that holds the lazy view", () => {
    expect(lazyGantt).toContain('import("./gantt-view")');
    expect(project).toContain("@/features/gantt/lazy-gantt");
  });

  it("is not loaded by anything the project page loads at start, by an import, an effect import or a re-export", () => {
    for (const [name, source] of Object.entries({ project, lazyGantt, controls, search, skeleton })) {
      const leaked = staticImports(source).filter((specifier) => CHUNKED.includes(specifier));
      expect(leaked, name).toEqual([]);
    }
  });
});
