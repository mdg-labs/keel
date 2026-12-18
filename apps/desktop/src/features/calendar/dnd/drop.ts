import { addDays } from "@/features/filters/ast";
import type {
  Command_Deserialize,
  ItemRow_Serialize,
  LocalDate,
  Patch,
} from "@/lib/bindings.gen";
import { dayText } from "../calendar-days";

/** The two dates of an item; either can be missing, never both of an item that is on the calendar. */
export type Dates = { start: LocalDate | null; due: LocalDate | null };

/**
 * What the pointer or a key does to an item's dates: moves both by `by` days (the one an item
 * with a single date has), or puts the start date or the due date on the day `to`.
 */
export type Gesture =
  | { type: "move"; by: number }
  | { type: "start"; to: LocalDate }
  | { type: "due"; to: LocalDate };

/** The keys of a chip that change its dates (the calendar's keys in `keymap.ts`). */
export type ChipCommand =
  | "move-earlier"
  | "move-later"
  | "move-week-earlier"
  | "move-week-later"
  | "due-earlier"
  | "due-later";

/** The dates `row` holds. */
export function datesOf(row: ItemRow_Serialize): Dates {
  return { start: row.node.start_date, due: row.node.due_date };
}

/**
 * The dates after `gesture`. A move keeps a span's length; an edge goes to the day it is put on
 * and stops at the other edge, so that the start stays on or before the due date (the core refuses
 * a due date before the start date). An edge the item does not have is not moved.
 */
export function apply(dates: Dates, gesture: Gesture): Dates {
  switch (gesture.type) {
    case "move":
      return {
        start: dates.start === null ? null : addDays(dates.start, gesture.by),
        due: dates.due === null ? null : addDays(dates.due, gesture.by),
      };
    case "start":
      if (dates.start === null) return dates;
      return {
        ...dates,
        start: dates.due !== null && gesture.to > dates.due ? dates.due : gesture.to,
      };
    case "due":
      if (dates.due === null) return dates;
      return {
        ...dates,
        due: dates.start !== null && gesture.to < dates.start ? dates.start : gesture.to,
      };
  }
}

/** The patch that gives a date the value `after`, and none for a date that stays. */
function patchOf(before: LocalDate | null, after: LocalDate | null): Patch<LocalDate> {
  if (before === after) return { type: "keep" };
  return after === null ? { type: "clear" } : { type: "set", value: after };
}

/** One change of an item's dates, and the one `UpdateItem` that makes it. */
export type Change = {
  id: string;
  key: string;
  title: string;
  before: Dates;
  after: Dates;
  command: Command_Deserialize;
};

/** The change `gesture` makes to the item of `row`, or `null` when the dates stay as they are. */
export function changeOf(row: ItemRow_Serialize, gesture: Gesture): Change | null {
  const before = datesOf(row);
  const after = apply(before, gesture);
  if (after.start === before.start && after.due === before.due) return null;
  const { id, key, title } = row.node;
  return {
    id,
    key,
    title,
    before,
    after,
    command: {
      type: "update_item",
      id,
      start_date: patchOf(before.start, after.start),
      due_date: patchOf(before.due, after.due),
    },
  };
}

/** The dates as text: one day, or "from to to" for a span. */
export function datesText({ start, due }: Dates): string {
  if (start !== null && due !== null && start !== due) return `${dayText(start)} to ${dayText(due)}`;
  const day = start ?? due;
  return day === null ? "no date" : dayText(day);
}

/**
 * What a key asks of the item of `row`: the gesture, or why the item stays where it is. The due
 * date keys move the due date alone, which an item with no due date has not got, and which does
 * not go before the start date.
 */
export function keyGesture(
  row: ItemRow_Serialize,
  command: ChipCommand,
): { gesture: Gesture } | { stays: string } {
  switch (command) {
    case "move-earlier":
      return { gesture: { type: "move", by: -1 } };
    case "move-later":
      return { gesture: { type: "move", by: 1 } };
    case "move-week-earlier":
      return { gesture: { type: "move", by: -7 } };
    case "move-week-later":
      return { gesture: { type: "move", by: 7 } };
    case "due-earlier":
    case "due-later": {
      const { start_date: start, due_date: due } = row.node;
      if (due === null) return { stays: "it has no due date" };
      const to = addDays(due, command === "due-earlier" ? -1 : 1);
      if (start !== null && to < start) return { stays: "it cannot end before it starts" };
      return { gesture: { type: "due", to } };
    }
  }
}

/** The items of `rows` with the dates of `pending` in place of the ones they hold. */
export function withPending(
  rows: readonly ItemRow_Serialize[],
  pending: { id: string; dates: Dates } | null,
): readonly ItemRow_Serialize[] {
  if (pending === null) return rows;
  return rows.map((row) =>
    row.node.id === pending.id
      ? {
          ...row,
          node: { ...row.node, start_date: pending.dates.start, due_date: pending.dates.due },
        }
      : row,
  );
}
