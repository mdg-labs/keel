import type { Condition } from "@/features/filters/ast";
import {
  conditionsFilter,
  conditionsOf,
  conditionsOfFilter,
  GROUP_BYS,
  type GroupBy,
  toFilterParam,
} from "@/features/filters/url";
import {
  customColumn,
  customFieldOf,
  type ListSearch,
  type ListSort,
  parseListSearch,
  type SortColumn,
  sortParams,
  sortsOf,
} from "@/features/list/list-search";
import type {
  ColumnKey,
  Filter_Deserialize,
  Filter_Serialize,
  GroupKey,
  LocalDate,
  SavedView_Serialize,
  SortSpec_Deserialize,
} from "@/lib/bindings.gen";

/**
 * The search parameters of the list and board routes with the saved view that is open: the `view`
 * parameter is the ID of the view, whose state the other parameters then start from.
 */
export type ViewSearch = ListSearch & { view?: string };

/** Reads the search parameters of a project's list or board; `view` is dropped unless it is a non-empty string. */
export function parseViewSearch(search: Record<string, unknown>): ViewSearch {
  return {
    ...parseListSearch(search),
    view: typeof search.view === "string" && search.view !== "" ? search.view : undefined,
  };
}

/** What a saved view keeps of the screen: the filter bar's conditions, the sort and the grouping. */
export type ViewState = {
  conditions: Condition[];
  sorts: ListSort[];
  group: GroupBy | null;
};

/** The state the URL carries. */
export function stateOfSearch(search: ListSearch): ViewState {
  return {
    conditions: conditionsOf(search.filter),
    sorts: sortsOf(search),
    group: search.group ?? null,
  };
}

/** The search parameters of a state; the ones it does not use are `undefined`, so that applying it clears them. */
export function searchOfState(
  state: ViewState,
): Pick<ListSearch, "filter" | "sort" | "dir" | "group"> {
  return {
    filter: toFilterParam(state.conditions),
    ...sortParams(state.sorts),
    group: state.group ?? undefined,
  };
}

/** Whether the URL carries a filter, a sort or a grouping. */
export function hasState(search: ListSearch): boolean {
  return (
    search.filter !== undefined ||
    search.sort !== undefined ||
    search.dir !== undefined ||
    search.group !== undefined
  );
}

/** What of a saved view cannot be shown or kept by the list: a part of its filter, a grouping by a custom field. */
export type Unsupported = { filter: number; group: boolean };

/** The state a saved view stands for, and what of it the list cannot show. */
export function stateOfView(view: SavedView_Serialize): {
  state: ViewState;
  unsupported: Unsupported;
} {
  const { conditions, unsupported } = conditionsOfFilter(view.filter);
  // The list offers no sort by the time of deletion: `sortsOf` leaves out a key that is not one of
  // its columns, so a view that names it opens in the order of the rest.
  const sorts = sortsOf(
    sortParams(
      view.sort.map((spec) => ({
        column:
          spec.key.type === "custom" ? customColumn(spec.key.field) : (spec.key.type as SortColumn),
        direction: spec.direction,
      })),
    ),
  );
  const grouping = view.group_by;
  const group = GROUP_BYS.find((candidate) => candidate === grouping?.type) ?? null;
  return {
    state: { conditions, sorts, group },
    unsupported: { filter: unsupported, group: grouping !== null && group === null },
  };
}

/** The key sorted by, as the core's sort spec of it. */
function sortSpecs(sorts: readonly ListSort[]): SortSpec_Deserialize[] {
  return sorts.map((sort) => {
    const field = customFieldOf(sort.column);
    return {
      key: field === null ? { type: sort.column as SortColumn } : { type: "custom", field },
      direction: sort.direction,
    };
  });
}

/**
 * The parts of a view that the screen's state sets, as the core stores them. A list has no
 * choice of columns yet, so a new view has none and picks its own.
 */
export function viewParts(
  state: ViewState,
  today: LocalDate,
): {
  filter: Filter_Deserialize;
  sort: SortSpec_Deserialize[];
  group_by: GroupKey | null;
  columns: ColumnKey[];
} {
  return {
    filter: conditionsFilter(state.conditions, today),
    sort: sortSpecs(state.sorts),
    group_by: state.group === null ? null : { type: state.group },
    columns: [],
  };
}

/** A day the relative presets are written with when two states are compared: reading them back drops it. */
const COMPARED_ON: LocalDate = "2000-01-01";

/** The sorted-key JSON of a value, so that two equal values written in another key order are equal strings. */
function canonical(value: unknown): string {
  return JSON.stringify(value, (_key, inner: unknown) =>
    typeof inner === "object" && inner !== null && !Array.isArray(inner)
      ? Object.fromEntries(Object.entries(inner).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)))
      : inner,
  );
}

/** The state as a saved view keeps it: what it writes and reads back, so equal views compare equal. */
function stored(state: ViewState): string {
  const { filter } = viewParts(state, COMPARED_ON);
  return canonical({
    conditions: conditionsOfFilter(filter as Filter_Serialize).conditions,
    sorts: state.sorts,
    group: state.group,
  });
}

/** Whether what is on screen differs from what the saved view keeps. */
export function isModified(search: ListSearch, view: SavedView_Serialize): boolean {
  return stored(stateOfSearch(search)) !== stored(stateOfView(view).state);
}
