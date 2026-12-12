import { type QueryClient, useQueryClient } from "@tanstack/react-query";
import { useEffect } from "react";
import {
  type ChangeEvent_Serialize,
  type ChangedEntity,
  events,
  type Query_Deserialize,
} from "./bindings.gen";
import { CORE_QUERY_KEY } from "./query-client";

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
};

/** Whether the change can alter the answer of a query of this type. */
export function affects(event: ChangeEvent_Serialize, query: Query_Deserialize["type"]): boolean {
  const reads = READS[query];
  if (reads === EVERYTHING || event.entities.length === 0) return true;
  return event.entities.some((entity) => reads.includes(entity.type));
}

/** Marks the core queries the change can alter as stale; the mounted ones refetch. */
export function invalidateAffected(client: QueryClient, event: ChangeEvent_Serialize) {
  return client.invalidateQueries({
    queryKey: [CORE_QUERY_KEY],
    predicate: (cached) => {
      const query = cached.queryKey[1] as Query_Deserialize | undefined;
      // A key without a query is not one this module made: refetch it rather than keep it stale.
      return query === undefined || affects(event, query.type);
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
