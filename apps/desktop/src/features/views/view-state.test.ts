import { describe, expect, it } from "vitest";
import type { SavedView_Serialize } from "@/lib/bindings.gen";
import { stateOfView } from "./view-state";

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
