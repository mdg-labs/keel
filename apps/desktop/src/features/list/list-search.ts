import { MAX_SORT_KEYS } from "@/features/filters/ast";
import {
  type FilterParam,
  type GroupBy,
  parseFilterParam,
  parseGroup,
} from "@/features/filters/url";
import type { Direction, FieldId, SortSpec_Deserialize } from "@/lib/bindings.gen";

/** The sort keys of the list: the columns a header can sort by, and the two dates of an item. */
export const SORT_COLUMNS = [
  "rank",
  "title",
  "status",
  "priority",
  "start_date",
  "due_date",
  "created_at",
  "updated_at",
] as const;
export type SortColumn = (typeof SORT_COLUMNS)[number];

/**
 * A project's custom field as a sort key, written `custom:<field id>` in the URL's `sort`. The
 * field is not checked here: one that is deleted, or has no order, sorts as no value.
 */
export type CustomSortColumn = `custom:${FieldId}`;

const CUSTOM_PREFIX = "custom:";

export const customColumn = (field: FieldId): CustomSortColumn => `${CUSTOM_PREFIX}${field}`;

/** The field a custom sort key stands for, `null` for a built-in column. */
export function customFieldOf(column: ListSortColumn): FieldId | null {
  return column.startsWith(CUSTOM_PREFIX) ? column.slice(CUSTOM_PREFIX.length) : null;
}

export type ListSortColumn = SortColumn | CustomSortColumn;

export type ListSort = { column: ListSortColumn; direction: Direction };

/** The order of the list until a sort is chosen: the order of the project's tree. */
export const DEFAULT_SORT: { column: SortColumn; direction: Direction } = {
  column: "rank",
  direction: "ascending",
};

/**
 * The search parameters of the list and board routes: the sort (`sort` is the columns, comma
 * separated, and `dir` their directions in the same order), the
 * filter bar's conditions, the grouping, and the item whose panel is open. The board ignores the
 * sort and the grouping and keeps them for the list.
 */
export type ListSearch = {
  sort?: string;
  dir?: string;
  filter?: FilterParam;
  group?: GroupBy;
  item?: string;
};

function parseSorts(search: Record<string, unknown>): ListSort[] {
  if (typeof search.sort !== "string") return [];
  const directions = typeof search.dir === "string" ? search.dir.split(",") : [];
  const sorts: ListSort[] = [];
  for (const [index, name] of search.sort.split(",").entries()) {
    const column: ListSortColumn | undefined =
      name.length > CUSTOM_PREFIX.length && name.startsWith(CUSTOM_PREFIX)
        ? (name as CustomSortColumn)
        : SORT_COLUMNS.find((candidate) => candidate === name);
    if (!column || sorts.some((sort) => sort.column === column)) continue;
    sorts.push({
      column,
      direction: directions[index] === "descending" ? "descending" : "ascending",
    });
  }
  return sorts.slice(0, MAX_SORT_KEYS);
}

/** The `sort` and `dir` parameters of `sorts`: the columns and their directions; both are left out for none. */
export function sortParams(sorts: readonly ListSort[]): Pick<ListSearch, "sort" | "dir"> {
  if (sorts.length === 0) return { sort: undefined, dir: undefined };
  return {
    sort: sorts.map((sort) => sort.column).join(","),
    dir: sorts.map((sort) => sort.direction).join(","),
  };
}

/**
 * Reads the search parameters of the URL. It is total: a value that is not one of the known ones
 * is dropped (see `parseFilterParam` for the filter), and the keys are always present, with
 * `undefined`, because the router merges what this returns over the raw parameters and would
 * otherwise keep the unknown value.
 */
export function parseListSearch(search: Record<string, unknown>): ListSearch {
  const sorts = parseSorts(search);
  return {
    ...sortParams(sorts),
    filter: parseFilterParam(search.filter),
    group: parseGroup(search.group),
    item: typeof search.item === "string" && search.item !== "" ? search.item : undefined,
  };
}

/** The keys the URL sorts by, in order; none while the list is in the order of the tree. */
export function sortsOf(search: ListSearch): ListSort[] {
  return parseSorts(search);
}

/** Whether `sorts` is manual order: the list is in the order of the project's ranks, ascending, which a drop changes. */
export function isManualOrder(sorts: readonly ListSort[]): boolean {
  const first = sorts[0] ?? DEFAULT_SORT;
  return first.column === "rank" && first.direction === "ascending";
}

/** What the core is asked to sort by: the keys in order, or the order of the tree for none. */
export function toSortSpecs(sorts: readonly ListSort[]): SortSpec_Deserialize[] {
  return (sorts.length === 0 ? [DEFAULT_SORT] : sorts).map((sort) => {
    const field = customFieldOf(sort.column);
    return {
      key: field === null ? { type: sort.column as SortColumn } : { type: "custom", field },
      direction: sort.direction,
    };
  });
}

/**
 * What a click on the header of `column` sorts by: that column alone, ascending, or descending
 * when it already is the first key ascending. A header is the quick way to one sort; the sort
 * menu is where several keys are combined.
 */
export function nextSorts(sorts: readonly ListSort[], column: SortColumn): ListSort[] {
  const first = sorts[0] ?? DEFAULT_SORT;
  const direction: Direction =
    first.column === column && first.direction === "ascending" ? "descending" : "ascending";
  return [{ column, direction }];
}

/** The keys with `column` added at the end, or `null` when they are already `MAX_SORT_KEYS` or have it. */
export function addSort(sorts: readonly ListSort[], column: ListSortColumn): ListSort[] | null {
  if (sorts.length >= MAX_SORT_KEYS || sorts.some((sort) => sort.column === column)) return null;
  return [...sorts, { column, direction: "ascending" }];
}
