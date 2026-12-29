import type { DependencyRow_Serialize } from "@/lib/bindings.gen";

/** What the mark of a violated dependency says (docs/design.md sections 6.11 and 6.12): the successor starts on or before the day the predecessor is due. */
export function startsBeforeText(predecessorKey: string | null): string {
  return `Starts before ${predecessorKey ?? "an unavailable item"} is due`;
}

/** The texts of the marks of each item, by its ID: one for each predecessor it starts before, in the core's order. */
export type Violations = ReadonlyMap<string, readonly string[]>;

/** The marks of the successors of the dependencies in state `violated`. */
export function violationsOf(rows: readonly DependencyRow_Serialize[]): Violations {
  const marks = new Map<string, string[]>();
  for (const { dependency, predecessor, state } of rows) {
    if (state !== "violated") continue;
    const text = startsBeforeText(predecessor?.key ?? null);
    const known = marks.get(dependency.to);
    if (known) known.push(text);
    else marks.set(dependency.to, [text]);
  }
  return marks;
}
