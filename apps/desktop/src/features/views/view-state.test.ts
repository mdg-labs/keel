import { describe, expect, it } from "vitest";
import type { FilterParam } from "@/features/filters/url";
import type { ListSearch } from "@/features/list/list-search";
import type { SavedView_Serialize } from "@/lib/bindings.gen";
import {
  hasState,
  isModified,
  searchOfState,
  stateOfSearch,
  stateOfView,
  viewUpdate,
} from "./view-state";

const view = (sort: SavedView_Serialize["sort"]) =>
  ({ filter: { type: "and", value: [] }, sort, group_by: null }) as unknown as SavedView_Serialize;

describe("the list state of a saved view", () => {
  it("leaves out a sort by the time of deletion, which the list does not offer, and keeps the others", () => {
    const { state } = stateOfView(
      view([
        { key: { type: "deleted_at" }, direction: "descending" },
        { key: { type: "title" }, direction: "descending" },
      ]),
    );
    expect(state.sorts).toEqual([{ column: "title", direction: "descending" }]);
  });
});

const FILTER: FilterParam = { v: 1, all: [{ field: "status", is: ["s1"] }] };
/** What a list leaves in the URL: a filter, a sort and a grouping. */
const SORTED: ListSearch = {
  filter: FILTER,
  sort: "due_date",
  dir: "descending",
  group: "priority",
};
const IN_PROGRESS = { type: "and", value: [{ type: "predicate", value: { type: "status", statuses: ["s1"] } }] };

/** A saved view of `kind` that stores the filter of `FILTER` and, whatever the kind shows of it, a sort and a grouping. */
const stored = (kind: SavedView_Serialize["kind"]) =>
  ({
    kind,
    filter: IN_PROGRESS,
    sort: [{ key: { type: "due_date" }, direction: "descending" }],
    group_by: { type: "priority" },
  }) as unknown as SavedView_Serialize;

describe("what a view keeps of the screen", () => {
  it("is the filter, the sort and the grouping for a list view", () => {
    expect(stateOfSearch(SORTED, "list")).toEqual({
      conditions: FILTER.all,
      sorts: [{ column: "due_date", direction: "descending" }],
      group: "priority",
    });
    expect(stateOfView(stored("list")).state).toEqual(stateOfSearch(SORTED, "list"));
  });

  it("is the filter alone for a board view, whatever the URL or the view stores", () => {
    const board = { conditions: FILTER.all, sorts: [], group: null };
    expect(stateOfSearch(SORTED, "board")).toEqual(board);
    expect(stateOfView(stored("board")).state).toEqual(board);
  });

  it("does not report a grouping of a board view as one the page cannot show", () => {
    const grouped = { ...stored("board"), group_by: { type: "custom", field: "f1" } };
    expect(stateOfView(grouped as unknown as SavedView_Serialize).unsupported.group).toBe(false);
    expect(stateOfView(grouped as unknown as SavedView_Serialize).state.group).toBeNull();
    expect(
      stateOfView({ ...grouped, kind: "list" } as unknown as SavedView_Serialize).unsupported.group,
    ).toBe(true);
  });
});

describe("the search parameters of a view's state", () => {
  it("name the filter, the sort and the grouping for a list, and clear what the state lacks", () => {
    expect(searchOfState(stateOfSearch(SORTED, "list"), "list")).toEqual(SORTED);
    expect(searchOfState(stateOfSearch({}, "list"), "list")).toEqual({
      filter: undefined,
      sort: undefined,
      dir: undefined,
      group: undefined,
    });
  });

  it("name only the filter for a board, so that the sort and grouping of the list stay in the URL", () => {
    const wanted = searchOfState(stateOfView(stored("board")).state, "board");
    expect(wanted).toEqual({ filter: FILTER });
    expect(Object.keys(wanted)).toEqual(["filter"]);
  });
});

describe("whether the URL carries state", () => {
  it("counts a sort or a grouping for a list and not for a board", () => {
    expect(hasState({ sort: "title" }, "list")).toBe(true);
    expect(hasState({ group: "status" }, "list")).toBe(true);
    expect(hasState({ sort: "title" }, "board")).toBe(false);
    expect(hasState({ dir: "descending", group: "status" }, "board")).toBe(false);
  });

  it("counts a filter for both", () => {
    expect(hasState({ filter: FILTER }, "list")).toBe(true);
    expect(hasState({ filter: FILTER }, "board")).toBe(true);
    expect(hasState({}, "list")).toBe(false);
    expect(hasState({}, "board")).toBe(false);
  });
});

describe("whether the screen differs from a view", () => {
  it("compares the sort and the grouping of a list view", () => {
    expect(isModified(SORTED, stored("list"))).toBe(false);
    expect(isModified({ ...SORTED, group: "status" }, stored("list"))).toBe(true);
    expect(isModified({ filter: FILTER }, stored("list"))).toBe(true);
  });

  it("compares the conditions alone of a board view", () => {
    expect(isModified({ filter: FILTER }, stored("board"))).toBe(false);
    expect(isModified(SORTED, stored("board"))).toBe(false);
    expect(isModified({ ...SORTED, filter: undefined }, stored("board"))).toBe(true);
  });
});

describe("what updating a view writes", () => {
  const today = "2026-01-01";

  it("is the filter, the sort and the grouping for a list view, and clears a grouping that is gone", () => {
    expect(viewUpdate(stateOfSearch(SORTED, "list"), "list", today)).toEqual({
      filter: { type: "set", value: IN_PROGRESS },
      sort: { type: "set", value: [{ key: { type: "due_date" }, direction: "descending" }] },
      group_by: { type: "set", value: { type: "priority" } },
    });
    expect(viewUpdate(stateOfSearch({ filter: FILTER }, "list"), "list", today).group_by).toEqual({
      type: "clear",
    });
  });

  it("is the filter alone for a board view, which keeps the stored sort and grouping", () => {
    expect(viewUpdate(stateOfSearch(SORTED, "board"), "board", today)).toEqual({
      filter: { type: "set", value: IN_PROGRESS },
      sort: { type: "keep" },
      group_by: { type: "keep" },
    });
  });
});

describe("a calendar view", () => {
  const today = "2026-01-01";

  it("keeps the filter alone, as a board view does, whatever the URL or the view stores", () => {
    const calendar = { conditions: FILTER.all, sorts: [], group: null };
    expect(stateOfSearch(SORTED, "calendar")).toEqual(calendar);
    expect(stateOfView(stored("calendar")).state).toEqual(calendar);
    expect(searchOfState(stateOfView(stored("calendar")).state, "calendar")).toEqual({ filter: FILTER });
    expect(hasState({ sort: "title", group: "status" }, "calendar")).toBe(false);
    expect(hasState({ filter: FILTER }, "calendar")).toBe(true);
  });

  it("compares the conditions alone and keeps the stored sort and grouping when updated", () => {
    expect(isModified(SORTED, stored("calendar"))).toBe(false);
    expect(isModified({ ...SORTED, filter: undefined }, stored("calendar"))).toBe(true);
    expect(viewUpdate(stateOfSearch(SORTED, "calendar"), "calendar", today)).toEqual({
      filter: { type: "set", value: IN_PROGRESS },
      sort: { type: "keep" },
      group_by: { type: "keep" },
    });
  });
});

describe("a Gantt view", () => {
  const today = "2026-01-01";

  it("keeps the filter alone, as a board view does, whatever the URL or the view stores", () => {
    const gantt = { conditions: FILTER.all, sorts: [], group: null };
    expect(stateOfSearch(SORTED, "gantt")).toEqual(gantt);
    expect(stateOfView(stored("gantt")).state).toEqual(gantt);
    expect(searchOfState(stateOfView(stored("gantt")).state, "gantt")).toEqual({ filter: FILTER });
    expect(hasState({ sort: "title", group: "status" }, "gantt")).toBe(false);
    expect(hasState({ filter: FILTER }, "gantt")).toBe(true);
  });

  it("compares the conditions alone and keeps the stored sort and grouping when updated", () => {
    expect(isModified(SORTED, stored("gantt"))).toBe(false);
    expect(isModified({ ...SORTED, filter: undefined }, stored("gantt"))).toBe(true);
    expect(viewUpdate(stateOfSearch(SORTED, "gantt"), "gantt", today)).toEqual({
      filter: { type: "set", value: IN_PROGRESS },
      sort: { type: "keep" },
      group_by: { type: "keep" },
    });
  });
});
