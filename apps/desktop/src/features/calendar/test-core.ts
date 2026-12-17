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
