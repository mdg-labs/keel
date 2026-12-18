import { type QueryClient, useQueryClient } from "@tanstack/react-query";
import { useEffect } from "react";
import {
  type ChangeEvent_Serialize,
  type ChangedEntity,
  events,
  type Query_Deserialize,
} from "./bindings.gen";
import { CORE_QUERY_KEY } from "./query-client";
import { WORKSPACE_INFO_KEY } from "./use-core";

type EntityKind = ChangedEntity["type"];

/** A query that depends on the whole document: any change can alter its answer. */
const EVERYTHING = "everything";

/** What the answer of an item read is made of: the item, its project, and what it refers to. */
const ITEM_READS: readonly EntityKind[] = [
  "item",
  "project",
  "workflow",
  "status",
  "field",
  "field_option",
  "person",
  "dropped_value",
];

/**
 * What the markers of the whole workspace (`nodes: null`) are read for: a project's duplicate
 * prefix, a status's or a field's duplicate name, a dependency on a cycle. A dependency is marked
 * for the cycle it lies on, which adding or removing another dependency changes, and which also
 * changes when an item at one of its ends is deleted or restored: a dependency with a deleted end
 * is not counted. An event names the kinds of entity only, so every item change refetches the
 * answer, which the readers of the workspace markers pick the duplicates and cycles from; the
 * markers of named items are `READS.markers`.
 */
const WORKSPACE_MARKER_READS: readonly EntityKind[] = [
  "project",
  "workflow",
  "status",
  "field",
  "dependency",
  "item",
];

/**
 * The kinds of changed entity that can alter the answer of each query. A query is refetched when
 * an event names one of its kinds; an event of any other kind leaves it alone. An event without
 * entities (a change that came from elsewhere, where "every view has to refresh") refetches every
 * mounted core query. Typed over every query, so a new query has to say what it depends on.
 *
 * A project's answer also depends on `item`: its item counter moves when an item is created, and
 * that command reports the item only.
 */
const READS: Record<Query_Deserialize["type"], readonly EntityKind[] | typeof EVERYTHING> = {
  workspace: ["workspace"],
  peers: EVERYTHING,
  list_people: ["person"],
  list_projects: ["project", "item"],
  get_project: ["project", "item"],
  list_workflows: ["workflow", "status"],
  list_fields: ["field", "field_option", "project"],
  get_item: ITEM_READS,
  item_by_key: ITEM_READS,
  list_children: ITEM_READS,
  items: ITEM_READS,
  search: ITEM_READS,
  markers: ITEM_READS,
  history: EVERYTHING,
  activity: EVERYTHING,
  list_views: ["view"],
  get_view: ["view"],
  list_dependencies: ["dependency", "item", "project"],
};

/**
 * Whether the change can alter the answer of a query. A query given by its type only is taken at
 * its widest: `markers` is then the markers of items.
 */
export function affects(
  event: ChangeEvent_Serialize,
  query: Query_Deserialize | Query_Deserialize["type"],
): boolean {
  const reads =
    typeof query !== "string" && query.type === "markers" && !query.nodes
      ? WORKSPACE_MARKER_READS
      : READS[typeof query === "string" ? query : query.type];
  if (reads === EVERYTHING || event.entities.length === 0) return true;
  return event.entities.some((entity) => reads.includes(entity.type));
}

/**
 * Marks the core queries the change can alter as stale; the mounted ones refetch. A change that
 * names no entity can be a newer Keel migrating the workspace, which makes it read-only: the
 * workspace info says so (`read_only`), and the notice and the disabled write controls follow it,
 * so it is read again too.
 */
export function invalidateAffected(client: QueryClient, event: ChangeEvent_Serialize) {
  if (event.entities.length === 0) void client.invalidateQueries({ queryKey: WORKSPACE_INFO_KEY });
  return client.invalidateQueries({
    queryKey: [CORE_QUERY_KEY],
    predicate: (cached) => {
      const query = cached.queryKey[1] as Query_Deserialize | undefined;
      // A key without a query is not one this module made: refetch it rather than keep it stale.
      return query === undefined || affects(event, query);
    },
  });
}

/**
 * Listens for `core-changed` and invalidates what the change affects. Resolves with the function
 * that stops listening.
 */
export function listenForCoreChanges(client: QueryClient): Promise<() => void> {
  return events.coreChanged.listen((event) => {
    void invalidateAffected(client, event.payload);
  });
}

/** Keeps the cache of the enclosing `QueryClientProvider` in step with the core; mount it once. */
export function useCoreEvents() {
  const client = useQueryClient();
  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | undefined;
    listenForCoreChanges(client).then(
      (stop) => {
        if (active) unlisten = stop;
        else stop();
      },
      (error: unknown) => {
        console.error("Keel: cannot listen for core-changed", error);
      },
    );
    return () => {
      active = false;
      unlisten?.();
    };
  }, [client]);
}
