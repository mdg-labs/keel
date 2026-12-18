// Support for the calendar's tests. The mock core answers an items query from the project and
// status predicates alone; the calendar asks for a range of days through the date predicates, so
// this puts them on the answer as the core reads them (`DateFilter`: `before` and `after` are
// strict, `between` includes both ends, `empty` is no date).
import type { DateFilter, Filter_Serialize, ItemRow_Serialize } from "@/lib/bindings.gen";

type Invoke = (command: string, args: unknown, options: unknown) => Promise<unknown>;

type Dated = { start_date: string | null; due_date: string | null };

function dateMatches(filter: DateFilter, value: string | null): boolean {
  switch (filter.type) {
    case "empty":
      return value === null;
    case "before":
      return value !== null && value < filter.date;
    case "after":
      return value !== null && value > filter.date;
    case "between":
      return value !== null && value >= filter.from && value <= filter.to;
  }
}

function matches(filter: Filter_Serialize, node: Dated): boolean {
  switch (filter.type) {
    case "and":
      return filter.value.every((part) => matches(part, node));
    case "or":
      return filter.value.some((part) => matches(part, node));
    case "not":
      return !matches(filter.value, node);
    case "predicate":
      if (filter.value.type === "start_date") return dateMatches(filter.value.date, node.start_date);
      if (filter.value.type === "due_date") return dateMatches(filter.value.date, node.due_date);
      return true;
  }
}

/**
 * Makes the answers to items queries honour the start and due date predicates, and the page asked
 * for, on top of what the mock core already filters. Call it after `installMockCore`. It returns
 * the pages the items queries asked for, in order.
 */
export function emulateDatePredicates(): { pages: { limit?: number; offset?: number }[] } {
  const asked: { limit?: number; offset?: number }[] = [];
  const internals = (window as unknown as { __TAURI_INTERNALS__: { invoke: Invoke } })
    .__TAURI_INTERNALS__;
  const invoke = internals.invoke;
  internals.invoke = async (command, args, options) => {
    const query =
      command === "core_query"
        ? (args as { query: { type: string; filter?: Filter_Serialize; page?: { limit?: number; offset?: number } } }).query
        : null;
    if (query?.type !== "items" || query.filter === undefined) return invoke(command, args, options);
    const { page, ...whole } = query;
    asked.push(page ?? {});
    const answer = (await invoke(command, { ...(args as object), query: whole }, options)) as {
      type: string;
      value: { rows: ItemRow_Serialize[]; total: number };
    };
    const rows = answer.value.rows.filter((row) => matches(query.filter as Filter_Serialize, row.node));
    const offset = page?.offset ?? 0;
    return {
      ...answer,
      value: { rows: rows.slice(offset, offset + (page?.limit ?? rows.length)), total: rows.length },
    };
  };
  return { pages: asked };
}

type Date_ = string | null;
type Patch_ = { type: "keep" } | { type: "set"; value: string } | { type: "clear" };

const patched = (patch: Patch_ | undefined, old: Date_): Date_ =>
  patch?.type === "set" ? patch.value : patch?.type === "clear" ? null : old;

/** The patch that gives a date that held `old` and was set to `now` its value back, and none for a date that stays (`undo_patch` of the core). */
const undoPatch = (old: Date_, now: Date_): Patch_ =>
  old === now ? { type: "keep" } : old === null ? { type: "clear" } : { type: "set", value: old };

/**
 * Makes `update_item` answer a change of dates as the core does, on top of what the mock core
 * already stores: a due date before the start date, or an item that is deleted or not there, is
 * refused with the core's text, and the answer carries the inverse that puts the dates back
 * (only the dates that changed). Call it after `installMockCore`.
 */
export function emulateDateEdits(shell: {
  state: { items: { id: string; start_date: Date_; due_date: Date_; tombstone?: unknown }[] };
}) {
  const internals = (window as unknown as { __TAURI_INTERNALS__: { invoke: Invoke } })
    .__TAURI_INTERNALS__;
  const invoke = internals.invoke;
  internals.invoke = async (command, args, options) => {
    const edit =
      command === "core_execute"
        ? (args as { command: { type: string; id: string; start_date?: Patch_; due_date?: Patch_ } }).command
        : null;
    if (edit?.type !== "update_item") return invoke(command, args, options);
    const item = shell.state.items.find((candidate) => candidate.id === edit.id);
    if (!item) {
      throw { kind: "not_found", entity: "item", id: edit.id, message: `item ${edit.id} not found` };
    }
    if (item.tombstone) {
      throw { kind: "validation", message: `invalid: item ${edit.id} is deleted` };
    }
    const start = patched(edit.start_date, item.start_date);
    const due = patched(edit.due_date, item.due_date);
    if (start !== null && due !== null && due < start) {
      throw {
        kind: "validation",
        message: `invalid: the due date ${due} is before the start date ${start}`,
      };
    }
    const before = { start: item.start_date, due: item.due_date };
    const answer = (await invoke(command, args, options)) as { inverse: unknown };
    if (start === before.start && due === before.due) return answer;
    return {
      ...answer,
      inverse: {
        type: "update_item",
        id: edit.id,
        title: null,
        start_date: undoPatch(before.start, start),
        due_date: undoPatch(before.due, due),
        priority: { type: "keep" },
      },
    };
  };
}
