import type { Dates } from "@/features/calendar/dnd/drop";
import { addDays } from "@/features/filters/ast";
import type { Command_Deserialize, LocalDate, Patch } from "@/lib/bindings.gen";
import { type GanttItem, isOverdue } from "./data";

export type { Dates };

/** The dates an item holds. */
export const datesOf = (item: Pick<GanttItem, "start" | "due">): Dates => ({
  start: item.start,
  due: item.due,
});

/** The keys of a focused row that change its dates (the Gantt keys in `keymap.ts`). */
export type DateKey = "move-earlier" | "move-later" | "due-earlier" | "due-later";

/** What a drag of a bar did: the bar moved by whole days, or one end of it was put on a day. */
export type DateDrag =
  | { mode: "move"; days: number }
  | { mode: "resize"; edge: "left" | "right"; day: LocalDate };

/** The dates after both are moved by `days`; a date the item does not have stays without one. */
export function shifted({ start, due }: Dates, days: number): Dates {
  return {
    start: start === null ? null : addDays(start, days),
    due: due === null ? null : addDays(due, days),
  };
}

/**
 * The dates after the end of the bar on the left or the right is put on `day`. The left end is the
 * start date and the right end the due date, the other way round for an item whose start is after
 * its due date (the bar is drawn between them). An end the item has no date for gets one.
 */
export function resized({ start, due }: Dates, edge: "left" | "right", day: LocalDate): Dates {
  const inverted = start !== null && due !== null && start > due;
  const startEnd = (edge === "left") !== inverted;
  return startEnd ? { start: day, due } : { start, due: day };
}

/** The dates after `drag`. */
export function draggedDates(dates: Dates, drag: DateDrag): Dates {
  return drag.mode === "move" ? shifted(dates, drag.days) : resized(dates, drag.edge, drag.day);
}

/**
 * What a key asks of the dates of an item, or why they stay: a day earlier or later for both, or
 * for the due date alone, which an item with no due date has not got and which does not go before
 * the start date (the core refuses a due date before the start date).
 */
export function keyDates(dates: Dates, key: DateKey): { dates: Dates } | { stays: string } {
  switch (key) {
    case "move-earlier":
      return { dates: shifted(dates, -1) };
    case "move-later":
      return { dates: shifted(dates, 1) };
    case "due-earlier":
    case "due-later": {
      if (dates.due === null) return { stays: "it has no due date" };
      const due = addDays(dates.due, key === "due-earlier" ? -1 : 1);
      if (dates.start !== null && due < dates.start) return { stays: "it cannot end before it starts" };
      return { dates: { start: dates.start, due } };
    }
  }
}

function patchOf(before: LocalDate | null, after: LocalDate | null): Patch<LocalDate> {
  if (before === after) return { type: "keep" };
  return after === null ? { type: "clear" } : { type: "set", value: after };
}

/** One change of an item's dates, and the one `UpdateItem` that makes it. */
export type DateChange = {
  id: string;
  key: string;
  title: string;
  after: Dates;
  command: Command_Deserialize;
};

/** The change that gives `item` the dates `after`, or `null` when it holds them already. */
export function dateChange(item: GanttItem, after: Dates): DateChange | null {
  if (item.start === after.start && item.due === after.due) return null;
  return {
    id: item.id,
    key: item.key,
    title: item.title,
    after,
    command: {
      type: "update_item",
      id: item.id,
      start_date: patchOf(item.start, after.start),
      due_date: patchOf(item.due, after.due),
    },
  };
}

/**
 * Where a row was dropped: under `parent` (`null` for the top of the outline), below the rows of
 * `above`, which are the rows that stand above the drop among that parent's children as the chart
 * draws them, in order, without the dragged row.
 */
export type RowDrop = { parent: string | null; above: readonly string[] };

/** One move of an item in the tree, and the one `MoveItem` that makes it. */
export type RowMove = {
  id: string;
  key: string;
  title: string;
  /** The node it goes under: the item `parent` names, or the project. */
  home: string;
  /** The sibling it is shown right after, `null` for the first place. */
  after: string | null;
  /** The rows above the drop among the children of `home`, as the chart draws them, in order. */
  above: readonly string[];
  /** Where it goes, as text: "under KEEL-3", or "to the top". */
  where: string;
  command: Command_Deserialize;
};

/**
 * The move that `drop` asks of `item`, or `null` when the item is already there. The place is
 * right after the nearest row above the drop that is a child of the new parent in the core's tree
 * (a row that a filter lifted to the top is not), or first when there is none.
 */
export function rowMove(
  items: readonly GanttItem[],
  item: GanttItem,
  drop: RowDrop,
  projectId: string,
): RowMove | null {
  const home = drop.parent ?? projectId;
  const byId = new Map(items.map((entry) => [entry.id, entry]));
  const after = [...drop.above].reverse().find((id) => byId.get(id)?.home === home) ?? null;
  const siblings = items.filter((entry) => entry.home === home);
  const now = siblings.findIndex((entry) => entry.id === item.id);
  if (item.home === home && (siblings[now - 1]?.id ?? null) === after) return null;
  // A row that a filter lifted to the top is not a child of the project in the core's tree, but
  // dropped on the place it is drawn in it stays where it is.
  if (item.home !== home && item.parent === drop.parent) {
    const drawn = items.filter((entry) => entry.parent === drop.parent);
    if ((drawn[drawn.findIndex((entry) => entry.id === item.id) - 1]?.id ?? null) === (drop.above.at(-1) ?? null)) {
      return null;
    }
  }
  const parent = drop.parent === null ? null : byId.get(drop.parent);
  return {
    id: item.id,
    key: item.key,
    title: item.title,
    home,
    after,
    above: drop.above,
    where: parent ? `under ${parent.key}` : "to the top",
    command: {
      type: "move_item",
      id: item.id,
      new_parent: home,
      place: after === null ? { type: "first" } : { type: "after", value: after },
    },
  };
}

/**
 * The command of `move` for the tree's stored children of its new parent, `stored`: right after the
 * last row above the drop that is one of them, or first when none is. A row shown under the
 * parent only because its own parent is deleted is not a stored child, and the core accepts only a
 * stored child as the sibling to go after.
 */
export function storedMove(move: RowMove, stored: readonly string[]): Command_Deserialize {
  const children = new Set(stored);
  const after = [...move.above].reverse().find((id) => id !== move.id && children.has(id)) ?? null;
  return {
    type: "move_item",
    id: move.id,
    new_parent: move.home,
    place: after === null ? { type: "first" } : { type: "after", value: after },
  };
}

/** Whether `id` is `ancestor` or stands below it in the outline. */
export function isWithin(items: readonly GanttItem[], id: string | null, ancestor: string): boolean {
  const byId = new Map(items.map((entry) => [entry.id, entry]));
  for (let at = id, steps = 0; at !== null && steps <= items.length; steps += 1) {
    if (at === ancestor) return true;
    at = byId.get(at)?.parent ?? null;
  }
  return false;
}

/** The items with the dates of the item `id` replaced, and whether it is overdue on `today` worked out again for its new due date. */
export function withDates(
  items: readonly GanttItem[],
  id: string,
  dates: Dates,
  today: LocalDate,
): readonly GanttItem[] {
  return items.map((item) =>
    item.id === id
      ? { ...item, start: dates.start, due: dates.due, overdue: isOverdue(dates.due, item.category, today) }
      : item,
  );
}

/**
 * The items with `move` made: the item is under its new parent and, among that parent's
 * children, right after the sibling it goes after (first without one). The order of the array is
 * the order of siblings, and a parent stays before its children.
 */
export function withMove(items: readonly GanttItem[], move: RowMove, parent: string | null): readonly GanttItem[] {
  const moved = items.find((item) => item.id === move.id);
  if (!moved || isWithin(items, parent, move.id)) return items;
  const rest = items.filter((item) => item !== moved);
  const placed = { ...moved, parent, home: move.home };
  let at: number;
  if (move.after !== null && rest.some((item) => item.id === move.after)) {
    at = rest.findIndex((item) => item.id === move.after) + 1;
  } else {
    const first = rest.findIndex((item) => item.parent === parent);
    at = first >= 0 ? first : parent === null ? rest.length : rest.findIndex((item) => item.id === parent) + 1;
  }
  return [...rest.slice(0, at), placed, ...rest.slice(at)];
}


/**
 * What the chart asks of the view for an edit. A drag or a key is sent to the core as one command;
 * the chart is left showing the core's answer, and, until it comes, the position the item was
 * dropped on (`dates` and `move` answer with the items as they are shown from then on, or with
 * `null` when nothing was sent). A link added or removed is shown only once the core has answered
 * and the dependencies have been read again, so those two have no answer to draw meanwhile: they
 * wait for the turn of the edit that is on its way, and the view says what came of them.
 */
export type GanttEdits = {
  /**
   * Whether an edit may start now: the workspace can be written to, no other edit is on its way and
   * the chart's reads are not unconfirmed after an edit.
   */
  allowed: () => boolean;
  dates: (id: string, drag: DateDrag) => readonly GanttItem[] | null;
  move: (id: string, drop: RowDrop) => readonly GanttItem[] | null;
  key: (key: DateKey, id: string) => void;
  /** A link was dragged from the end of the bar of `from` to the start of the bar of `to`: add that dependency. */
  addLink: (from: string, to: string) => void;
  /** The link `id` (the dependency's ID) was asked to go: remove that dependency. */
  removeLink: (id: string) => void;
};
