import type { ItemKind } from "@/components/marks";
import { addDays, utcDate } from "@/features/filters/ast";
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
  /**
   * The node the core shows the item under: its parent, or the nearest live ancestor, and the
   * project for an item at the top. `parent` is `null` for an item whose home a filter hides, so
   * this is what a move names.
   */
  home: string;
  kind: ItemKind;
  key: string;
  title: string;
  start: LocalDate | null;
  due: LocalDate | null;
  /** The category of the item's status, which colours its bar. */
  category: StatusCategory | null;
  /** Past its due day and not done. */
  overdue: boolean;
  /** What the row's warning mark says: a text for each predecessor the item starts before the due day of; none when no dependency is violated. */
  violations: readonly string[];
};

const DAY_MS = 86_400_000;

/** Whether an item due on `due`, in a status of `category`, is overdue on `today`: past its due day and not done. */
export function isOverdue(due: LocalDate | null, category: StatusCategory | null, today: LocalDate): boolean {
  return due !== null && due < today && category !== "done";
}

const utcOf = (day: LocalDate): number => utcDate(day).getTime();

/**
 * The local midnight that starts `day`, which is what the chart takes for the start of a day.
 * `new Date(year, …)` reads the years 0 to 99 as 1900 to 1999, so the year is set on its own.
 */
export function dateOf(day: LocalDate, offsetDays = 0): Date {
  const [year, month, date] = day.split("-").map(Number) as [number, number, number];
  const moved = new Date(2000, 0, 1);
  moved.setFullYear(year, month - 1, date + offsetDays);
  moved.setHours(0, 0, 0, 0);
  return moved;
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

/**
 * Whether `time` is nearer to the midnight that ends its day (`after`) than to the one that starts
 * it (`before`); halfway goes to the later one. A day is 23 or 25 hours long where the clocks change.
 */
export function nearerTheEnd(time: number, before: number, after: number): boolean {
  return after - time <= time - before;
}

/** The calendar day that the local time `date` is nearest to: a date a drag leaves between two midnights goes to the closer one. */
export function dayOf(date: Date): LocalDate {
  const pad = (value: number, width: number) => String(value).padStart(width, "0");
  const day: LocalDate = `${pad(date.getFullYear(), 4)}-${pad(date.getMonth() + 1, 2)}-${pad(date.getDate(), 2)}`;
  const time = date.getTime();
  return nearerTheEnd(time, dateOf(day).getTime(), dateOf(day, 1).getTime()) ? addDays(day, 1) : day;
}

/** The whole days from `from` to `to`, negative when `to` is the earlier one. */
export function daysBetween(from: LocalDate, to: LocalDate): number {
  return Math.round((utcOf(to) - utcOf(from)) / DAY_MS);
}

/** How many days a span covers. */
export function lengthOf(span: { first: LocalDate; last: LocalDate }): number {
  return Math.round((utcOf(span.last) - utcOf(span.first)) / DAY_MS) + 1;
}

/** The place of each child under each parent in the tree's sibling order: parent ID to child ID to place. */
export type SiblingOrder = ReadonlyMap<string, ReadonlyMap<string, number>>;

/**
 * `rows` with the children of each parent in the tree's sibling order, which is what `order`
 * says (the rows of `list_children`): the order that the create and move commands make, and that
 * the rank, which only the flat views follow, does not. A row that `order` does not know keeps the
 * place its rank gave it, after the ones it knows; rows of different parents keep the order of
 * their first rows.
 */
function inTreeOrder(rows: readonly ItemRow_Serialize[], order: SiblingOrder): readonly ItemRow_Serialize[] {
  if (order.size === 0) return rows;
  const first = new Map<string | null, number>();
  rows.forEach((row, at) => {
    const parent = row.shown_parent ?? null;
    if (!first.has(parent)) first.set(parent, at);
  });
  const parentOf = (row: ItemRow_Serialize) => row.shown_parent ?? null;
  const placeOf = (row: ItemRow_Serialize) =>
    order.get(parentOf(row) ?? "")?.get(row.node.id) ?? Number.MAX_SAFE_INTEGER;
  return [...rows].sort(
    (a, b) =>
      (first.get(parentOf(a)) as number) - (first.get(parentOf(b)) as number) || placeOf(a) - placeOf(b),
  );
}

/**
 * The items of a project as the outline the chart shows: every parent before its children, the
 * children of each in the order of the tree (`order`, and where it has none, the order of
 * `rows`, which is the order of their ranks). An item whose parent is not in `rows` (a filter
 * that hides the parent) stands at the top, where the core's own listing puts it too.
 */
export function buildItems(
  rows: readonly ItemRow_Serialize[],
  statuses: ReadonlyMap<string, Status_Serialize>,
  today: LocalDate,
  order: SiblingOrder = new Map(),
): GanttItem[] {
  const present = new Set(rows.map((row) => row.node.id));
  const children = new Map<string | null, ItemRow_Serialize[]>();
  for (const row of inTreeOrder(rows, order)) {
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
      home: row.shown_parent ?? row.project,
      kind: node.kind as ItemKind,
      key: node.key,
      title: node.title,
      start: node.start_date,
      due: node.due_date,
      category: status?.category ?? null,
      overdue: isOverdue(node.due_date, status?.category ?? null, today),
      violations: [],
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
    a.home === b.home &&
    a.kind === b.kind &&
    a.key === b.key &&
    a.title === b.title &&
    a.start === b.start &&
    a.due === b.due &&
    a.category === b.category &&
    a.overdue === b.overdue &&
    a.violations.length === b.violations.length &&
    a.violations.every((text, at) => text === b.violations[at])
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
