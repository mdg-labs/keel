import type { ItemKind } from "@/components/marks";
import type {
  ItemRow_Serialize,
  LocalDate,
  Status_Serialize,
  StatusCategory,
} from "@/lib/bindings.gen";

/** What the chart draws of an item: a row of the grid and, with a date, a bar. */
export type GanttItem = {
  id: string;
  /** The item the row is shown under; `null` for a row at the top of the outline. */
  parent: string | null;
  kind: ItemKind;
  key: string;
  title: string;
  start: LocalDate | null;
  due: LocalDate | null;
  /** The category of the item's status, which colours its bar. */
  category: StatusCategory | null;
  /** Past its due day and not done. */
  overdue: boolean;
};

const DAY_MS = 86_400_000;

function utcOf(day: LocalDate): number {
  const [year, month, date] = day.split("-").map(Number) as [number, number, number];
  return Date.UTC(year, month - 1, date);
}

/** The local midnight that starts `day`, which is what the chart takes for the start of a day. */
export function dateOf(day: LocalDate, offsetDays = 0): Date {
  const [year, month, date] = day.split("-").map(Number) as [number, number, number];
  return new Date(year, month - 1, date + offsetDays);
}

/**
 * The days a bar covers: from the first to the last, both included. An item with one date is a
 * one-day bar on it, one with none has no bar. A start after the due day (which the core accepts)
 * is drawn as the span between them.
 */
export function spanOf(item: Pick<GanttItem, "start" | "due">): { first: LocalDate; last: LocalDate } | null {
  const { start, due } = item;
  if (start === null && due === null) return null;
  if (start === null || due === null) {
    const only = (start ?? due) as LocalDate;
    return { first: only, last: only };
  }
  return start <= due ? { first: start, last: due } : { first: due, last: start };
}

/** How many days a span covers. */
export function lengthOf(span: { first: LocalDate; last: LocalDate }): number {
  return Math.round((utcOf(span.last) - utcOf(span.first)) / DAY_MS) + 1;
}

/**
 * The items of a project as the outline the chart shows: every parent before its children, the
 * children of each in the order of `rows`, which is the order of their ranks. An item whose parent
 * is not in `rows` (a filter that hides the parent) stands at the top, where the core's own
 * listing puts it too.
 */
export function buildItems(
  rows: readonly ItemRow_Serialize[],
  statuses: ReadonlyMap<string, Status_Serialize>,
  today: LocalDate,
): GanttItem[] {
  const present = new Set(rows.map((row) => row.node.id));
  const children = new Map<string | null, ItemRow_Serialize[]>();
  for (const row of rows) {
    const shown = row.shown_parent ?? null;
    const parent = shown !== null && shown !== row.node.id && present.has(shown) ? shown : null;
    const siblings = children.get(parent);
    if (siblings) siblings.push(row);
    else children.set(parent, [row]);
  }

  const items: GanttItem[] = [];
  const seen = new Set<string>();
  const visit = (row: ItemRow_Serialize, parent: string | null) => {
    if (seen.has(row.node.id)) return;
    seen.add(row.node.id);
    const { node } = row;
    const status = row.shown_status ? statuses.get(row.shown_status) : undefined;
    items.push({
      id: node.id,
      parent,
      kind: node.kind as ItemKind,
      key: node.key,
      title: node.title,
      start: node.start_date,
      due: node.due_date,
      category: status?.category ?? null,
      overdue: node.due_date !== null && node.due_date < today && status?.category !== "done",
    });
    for (const child of children.get(node.id) ?? []) visit(child, node.id);
  };
  for (const row of children.get(null) ?? []) visit(row, null);
  // A cycle in the parents cannot be reached from the top; it is shown flat rather than dropped.
  for (const row of rows) visit(row, null);
  return items;
}

/** Whether two items draw the same row and bar. */
export function sameItem(a: GanttItem, b: GanttItem): boolean {
  return (
    a.parent === b.parent &&
    a.kind === b.kind &&
    a.key === b.key &&
    a.title === b.title &&
    a.start === b.start &&
    a.due === b.due &&
    a.category === b.category &&
    a.overdue === b.overdue
  );
}

/** The first and last day any bar covers, or `null` when no item has a date. */
export function extentOf(items: readonly GanttItem[]): { first: LocalDate; last: LocalDate } | null {
  let first: LocalDate | null = null;
  let last: LocalDate | null = null;
  for (const item of items) {
    const span = spanOf(item);
    if (!span) continue;
    if (first === null || span.first < first) first = span.first;
    if (last === null || span.last > last) last = span.last;
  }
  return first === null || last === null ? null : { first, last };
}
