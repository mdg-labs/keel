import { QueryClient, QueryObserver } from "@tanstack/react-query";
import { describe, expect, it } from "vitest";
import type { ChangeEvent_Serialize, ChangedEntity, Marker, Query_Deserialize } from "./bindings.gen";
import { affects, invalidateAffected } from "./core-events";
import { coreQueryKey } from "./query-client";

function event(...entities: ChangedEntity["type"][]): ChangeEvent_Serialize {
  return {
    command_id: entities.length > 0 ? "c1" : null,
    entities: entities.map((type) => ({ type, id: "x" }) as ChangedEntity),
    version: "01",
  };
}

type QueryType = Query_Deserialize["type"];

describe("which queries a change affects", () => {
  it("refetches a query for the kinds it reads and leaves it alone for the others", () => {
    const reads: [QueryType, ChangedEntity["type"][], ChangedEntity["type"][]][] = [
      ["workspace", ["workspace"], ["project", "item", "person", "view"]],
      ["list_people", ["person"], ["project", "item", "workflow", "view"]],
      ["list_projects", ["project", "item"], ["person", "workflow", "field", "view"]],
      ["get_project", ["project", "item"], ["person", "workflow", "field", "view"]],
      ["list_workflows", ["workflow", "status"], ["project", "item", "field", "view"]],
      ["list_fields", ["field", "field_option", "project"], ["item", "workflow", "person", "view"]],
      ["items", ["item", "project", "workflow", "status", "field", "person"], ["view", "workspace"]],
      ["get_item", ["item", "field_option"], ["view", "workspace"]],
      ["list_views", ["view"], ["project", "item", "person", "workflow", "field"]],
      ["get_view", ["view"], ["project", "item", "person", "workflow", "field"]],
    ];
    for (const [query, affecting, unrelated] of reads) {
      for (const kind of affecting) expect(affects(event(kind), query), `${query} / ${kind}`).toBe(true);
      for (const kind of unrelated) expect(affects(event(kind), query), `${query} / ${kind}`).toBe(false);
    }
  });

  it("refetches the markers of the workspace for the kinds that carry them and those of items for item changes", () => {
    const workspace: Query_Deserialize = { type: "markers", nodes: null };
    const items: Query_Deserialize = { type: "markers", nodes: ["i1"] };
    for (const kind of ["project", "workflow", "status", "field", "dependency", "item"] as const) {
      expect(affects(event(kind), workspace), `workspace / ${kind}`).toBe(true);
    }
    for (const kind of ["person", "field_option", "view"] as const) {
      expect(affects(event(kind), workspace), `workspace / ${kind}`).toBe(false);
    }
    for (const kind of ["item", "project", "workflow", "status", "field", "field_option"] as const) {
      expect(affects(event(kind), items), `items / ${kind}`).toBe(true);
    }
    for (const kind of ["view", "workspace"] as const) {
      expect(affects(event(kind), items), `items / ${kind}`).toBe(false);
    }
    expect(affects(event(), workspace)).toBe(true);
  });

  it("clears the cycle marker of a dependency when an item at one of its ends is deleted, without a refetch asked for", async () => {
    const cycle: Marker = { type: "dependency_cycle", dependency: "d1" };
    let deleted = false;
    const client = new QueryClient();
    const observer = new QueryObserver(client, {
      queryKey: coreQueryKey({ type: "markers", nodes: null }),
      queryFn: async () => (deleted ? [] : [cycle]),
    });
    const stop = observer.subscribe(() => {});
    try {
      await observer.refetch();
      expect(observer.getCurrentResult().data).toEqual([cycle]);
      deleted = true;
      await invalidateAffected(client, event("item"));
      expect(observer.getCurrentResult().data).toEqual([]);
    } finally {
      stop();
      client.clear();
    }
  });

  it("refetches the queries that read the whole document for any change", () => {
    for (const query of ["peers", "history", "activity"] as const) {
      expect(affects(event("view"), query)).toBe(true);
    }
  });

  it("refetches every query for a change that names no entity", () => {
    for (const query of ["workspace", "list_views", "list_people", "items"] as const) {
      expect(affects(event(), query)).toBe(true);
    }
  });

  it("refetches a query when any one of several entities is one it reads", () => {
    expect(affects(event("view", "person"), "list_people")).toBe(true);
  });
});
