import { describe, expect, it } from "vitest";
import { MAX_SORT_KEYS } from "@/features/filters/ast";
import {
  addSort,
  customColumn,
  customFieldOf,
  type ListSort,
  nextSorts,
  parseListSearch,
  SORT_COLUMNS,
  sortParams,
  sortsOf,
  toSortSpecs,
} from "./list-search";

const asc = (column: ListSort["column"]): ListSort => ({ column, direction: "ascending" });
const desc = (column: ListSort["column"]): ListSort => ({ column, direction: "descending" });

describe("the sort parameters", () => {
  it("reads one key as the single-column form always did", () => {
    const search = parseListSearch({ sort: "title", dir: "descending" });
    expect(search).toMatchObject({ sort: "title", dir: "descending" });
    expect(sortsOf(search)).toEqual([desc("title")]);
  });

  it("reads several keys with their directions in order", () => {
    const search = parseListSearch({ sort: "due_date,title,priority", dir: "ascending,descending" });
    expect(sortsOf(search)).toEqual([asc("due_date"), desc("title"), asc("priority")]);
  });

  it("round-trips the keys through sortParams", () => {
    const sorts = [desc("priority"), asc("title"), desc("updated_at")];
    expect(sortsOf(parseListSearch({ ...sortParams(sorts) }))).toEqual(sorts);
  });

  it("drops unknown and repeated columns; a direction belongs to the column at its place", () => {
    const search = parseListSearch({
      sort: "nonsense,title,title,priority,due",
      dir: "sideways,descending,ascending,sideways",
    });
    expect(sortsOf(search)).toEqual([desc("title"), asc("priority")]);
    expect(search).toMatchObject({ sort: "title,priority", dir: "descending,ascending" });
  });

  it("drops a sort that is not text, and a search without one has none", () => {
    expect(sortsOf(parseListSearch({ sort: 3 }))).toEqual([]);
    expect(parseListSearch({})).toMatchObject({ sort: undefined, dir: undefined });
  });

  it("keeps no more than the core accepts", () => {
    const search = parseListSearch({ sort: SORT_COLUMNS.join(",") });
    expect(sortsOf(search)).toHaveLength(MAX_SORT_KEYS);
    expect(SORT_COLUMNS.length).toBe(MAX_SORT_KEYS);
  });

  it("sends the order of the tree for no keys, and the keys in order otherwise", () => {
    expect(toSortSpecs([])).toEqual([{ key: { type: "rank" }, direction: "ascending" }]);
    expect(toSortSpecs([desc("due_date"), asc("title")])).toEqual([
      { key: { type: "due_date" }, direction: "descending" },
      { key: { type: "title" }, direction: "ascending" },
    ]);
  });
});

describe("changing the sort", () => {
  it("makes a clicked header the first key, ascending, then descending", () => {
    expect(nextSorts([], "title")).toEqual([asc("title")]);
    expect(nextSorts([asc("title")], "title")).toEqual([desc("title")]);
    expect(nextSorts([desc("title")], "title")).toEqual([asc("title")]);
  });

  it("sorts by the clicked column alone", () => {
    expect(nextSorts([asc("title"), desc("priority")], "priority")).toEqual([asc("priority")]);
    expect(nextSorts([asc("title"), desc("priority")], "title")).toEqual([desc("title")]);
  });

  it("reads the order of the tree as ascending by rank", () => {
    expect(nextSorts([], "rank")).toEqual([desc("rank")]);
  });

  it("adds a key at the end and refuses more than the core accepts", () => {
    expect(addSort([asc("title")], "priority")).toEqual([asc("title"), asc("priority")]);
    expect(addSort([asc("title")], "title")).toBeNull();
    const full = Array.from({ length: MAX_SORT_KEYS }, () => asc("title"));
    expect(addSort(full, "priority")).toBeNull();
  });

  it("reads a custom field as a key, and keeps it in the URL form", () => {
    const sorts = [desc(customColumn("f1")), asc("title")];
    const params = sortParams(sorts);
    expect(params).toEqual({ sort: "custom:f1,title", dir: "descending,ascending" });
    expect(sortsOf(parseListSearch({ ...params }))).toEqual(sorts);
  });

  it("drops a custom key with no field and a custom key twice", () => {
    const search = parseListSearch({ sort: "custom:,custom:f1,custom:f1,custom" });
    expect(sortsOf(search)).toEqual([asc("custom:f1")]);
  });

  it("sends a custom field as the core's custom sort key", () => {
    expect(toSortSpecs([desc(customColumn("f1")), asc("due_date")])).toEqual([
      { key: { type: "custom", field: "f1" }, direction: "descending" },
      { key: { type: "due_date" }, direction: "ascending" },
    ]);
  });

  it("names the field of a custom key, and none for a built-in column", () => {
    expect(customFieldOf(customColumn("f1"))).toBe("f1");
    expect(customFieldOf("title")).toBeNull();
  });

  it("adds a custom key once", () => {
    expect(addSort([asc("title")], customColumn("f1"))).toEqual([asc("title"), asc("custom:f1")]);
    expect(addSort([asc("custom:f1")], customColumn("f1"))).toBeNull();
  });
});
