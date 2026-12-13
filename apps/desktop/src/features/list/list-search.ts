import type { Direction, SortSpec_Deserialize } from "@/lib/bindings.gen";

/** The built-in sort keys a column header can sort by. */
export const SORT_COLUMNS = [
  "rank",
  "title",
  "status",
  "priority",
  "start_date",
  "due_date",
] as const;
export type SortColumn = (typeof SORT_COLUMNS)[number];

export type ListSort = { column: SortColumn; direction: Direction };

/** The order of the list until a header is clicked: the order of the project's tree. */
export const DEFAULT_SORT: ListSort = { column: "rank", direction: "ascending" };

/** The search parameters of the list route: the sort, and the item whose panel is open. */
export type ListSearch = { sort?: SortColumn; dir?: Direction; item?: string };

/**
 * Reads the search parameters of the URL. A value that is not one of the known ones is dropped:
 * the keys are always present, with `undefined`, because the router merges what this returns over
 * the raw parameters and would otherwise keep the unknown value.
 */
export function parseListSearch(search: Record<string, unknown>): ListSearch {
  return {
    sort: SORT_COLUMNS.find((column) => column === search.sort),
    dir: search.dir === "ascending" || search.dir === "descending" ? search.dir : undefined,
    item: typeof search.item === "string" && search.item !== "" ? search.item : undefined,
  };
}

export function sortOf(search: ListSearch): ListSort {
  if (!search.sort) return DEFAULT_SORT;
  return { column: search.sort, direction: search.dir ?? "ascending" };
}

export function toSortSpec(sort: ListSort): SortSpec_Deserialize {
  return { key: { type: sort.column }, direction: sort.direction };
}

/** What a click on the header of `column` sorts by: ascending first, then the other way. */
export function nextSort(current: ListSort, column: SortColumn): ListSort {
  if (current.column === column && current.direction === "ascending") {
    return { column, direction: "descending" };
  }
  return { column, direction: "ascending" };
}
