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
  Patch,
  SavedView_Serialize,
  SortSpec_Deserialize,
  ViewKind,
} from "@/lib/bindings.gen";

/**
 * The search parameters of the list, board, calendar and Gantt routes with the saved view that is open: the `view`
 * parameter is the ID of the view, whose state the other parameters then start from.
 */
export type ViewSearch = ListSearch & { view?: string };

/** Reads the search parameters of a project's list or board (the calendar adds its own); `view` is dropped unless it is a non-empty string. */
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

/**
 * Whether a view of `kind` keeps the sort and the grouping. The board, the calendar and the Gantt
 * chart show and edit only the filter: the list's sort and grouping stay in the URL for the list,
 * and a board, calendar or Gantt view neither saves them, compares them nor writes them back.
 */
function keepsLayout(kind: ViewKind): boolean {
  return kind !== "board" && kind !== "calendar" && kind !== "gantt";
}

/** The state the URL carries, as a view of `kind` keeps it. */
export function stateOfSearch(search: ListSearch, kind: ViewKind): ViewState {
  const keeps = keepsLayout(kind);
  return {
    conditions: conditionsOf(search.filter),
    sorts: keeps ? sortsOf(search) : [],
    group: keeps ? (search.group ?? null) : null,
  };
}

/**
 * The search parameters of a state of a view of `kind`. For the list the ones the state does not
 * use are `undefined`, so that applying it clears them; for the other pages only the filter is named, so
 * that a change of the open page's URL leaves the list's sort and grouping in it as they are. The
 * sidebar's link to a view starts a new URL instead, of these and the view's ID.
 */
export function searchOfState(
  state: ViewState,
  kind: ViewKind,
): Pick<ListSearch, "filter" | "sort" | "dir" | "group"> {
  const filter = toFilterParam(state.conditions);
  if (!keepsLayout(kind)) return { filter };
  return { filter, ...sortParams(state.sorts), group: state.group ?? undefined };
}

/** Whether the URL carries what a view of `kind` keeps: a filter, and for the list a sort or a grouping. */
export function hasState(search: ListSearch, kind: ViewKind): boolean {
  return (
    search.filter !== undefined ||
    (keepsLayout(kind) &&
      (search.sort !== undefined || search.dir !== undefined || search.group !== undefined))
  );
}

/** What of a saved view cannot be shown or kept by the list: a part of its filter, a grouping by a custom field. */
export type Unsupported = { filter: number; group: boolean };

/** The state a saved view stands for, as a view of its kind keeps it, and what of it the page cannot show. */
export function stateOfView(view: SavedView_Serialize): {
  state: ViewState;
  unsupported: Unsupported;
} {
  const { conditions, unsupported } = conditionsOfFilter(view.filter);
  // The list offers no sort by the time of deletion or by the place in the tree, and the core refuses
  // both in a saved view. A stored view is read as it is: `sortsOf` leaves out a key that is not one
  // of the list's columns, so a view that names one opens in the order of the rest.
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
  if (!keepsLayout(view.kind)) {
    return {
      state: { conditions, sorts: [], group: null },
      unsupported: { filter: unsupported, group: false },
    };
  }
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

/**
 * The fields of an `update_view` that put the state on screen into a view of `kind`. The board,
 * the calendar and the Gantt chart neither show nor edit the sort and the grouping, so they leave the stored ones alone.
 */
export function viewUpdate(
  state: ViewState,
  kind: ViewKind,
  today: LocalDate,
): {
  filter: Patch<Filter_Deserialize>;
  sort: Patch<SortSpec_Deserialize[]>;
  group_by: Patch<GroupKey>;
} {
  const parts = viewParts(state, today);
  const filter: Patch<Filter_Deserialize> = { type: "set", value: parts.filter };
  if (!keepsLayout(kind)) return { filter, sort: { type: "keep" }, group_by: { type: "keep" } };
  return {
    filter,
    sort: { type: "set", value: parts.sort },
    group_by: parts.group_by ? { type: "set", value: parts.group_by } : { type: "clear" },
  };
}

/** Whether what is on screen differs from what the saved view keeps. */
export function isModified(search: ListSearch, view: SavedView_Serialize): boolean {
  return stored(stateOfSearch(search, view.kind)) !== stored(stateOfView(view).state);
}
