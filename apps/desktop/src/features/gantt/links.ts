import { startsBeforeText } from "@/features/calendar/violations";
import type { DependencyRow_Serialize } from "@/lib/bindings.gen";
import type { GanttItem } from "./data";

/** What the chart draws of a dependency: a finish-to-start link from `from`'s bar to `to`'s. */
export type GanttLink = {
  /** The dependency's ID, which is also the link's ID on the chart. */
  id: string;
  /** The predecessor: the item that has to finish first. */
  from: string;
  /** The successor: the item that waits. */
  to: string;
  /** The key of the predecessor, `null` when the core could not read the item. */
  fromKey: string | null;
  /** The key of the successor, `null` when the core could not read the item. */
  toKey: string | null;
  /** The successor starts on or before the day the predecessor is due. */
  violated: boolean;
};

/** What stands for an item whose key is not known. */
const UNAVAILABLE = "An unavailable item";

/** The link's tooltip: why it is violated, or what it says when it is kept. */
export function linkText(link: GanttLink): string {
  const from = link.fromKey ?? "the item";
  const to = link.toKey ?? "The item";
  return link.violated ? `${to} starts before ${from} is due` : `${to} waits for ${from}`;
}

/** What the toast of a dependency that was added or removed says. */
export function pairText(link: Pick<GanttLink, "fromKey" | "toKey">, verb: "waits for" | "no longer waits for"): string {
  return `${link.toKey ?? UNAVAILABLE} ${verb} ${link.fromKey ?? UNAVAILABLE.toLowerCase()}`;
}

/** The links of the dependencies `ListDependencies` answered with, in the core's order. */
export function linksOf(rows: readonly DependencyRow_Serialize[]): GanttLink[] {
  return rows.map(({ dependency, predecessor, successor, state }) => ({
    id: dependency.id,
    from: dependency.from,
    to: dependency.to,
    fromKey: predecessor?.key ?? null,
    toKey: successor?.key ?? null,
    violated: state === "violated",
  }));
}

/** Whether two links draw the same line in the same colour. */
export function sameLink(a: GanttLink, b: GanttLink): boolean {
  return (
    a.from === b.from &&
    a.to === b.to &&
    a.fromKey === b.fromKey &&
    a.toKey === b.toKey &&
    a.violated === b.violated
  );
}

/**
 * `items` with the warning marks of the violated links: each successor carries a text for every
 * predecessor it starts before the due day of, in the order of `links`. The marks come from the
 * links alone, which the core answered, and not from the dates drawn.
 */
export function markViolations(items: readonly GanttItem[], links: readonly GanttLink[]): readonly GanttItem[] {
  const marks = new Map<string, string[]>();
  for (const link of links) {
    if (!link.violated) continue;
    const text = startsBeforeText(link.fromKey);
    const known = marks.get(link.to);
    if (known) known.push(text);
    else marks.set(link.to, [text]);
  }
  if (marks.size === 0) return items;
  return items.map((item) => {
    const violations = marks.get(item.id);
    return violations ? { ...item, violations } : item;
  });
}
