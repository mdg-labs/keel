import { useQuery } from "@tanstack/react-query";
import { ITEM_KINDS, PRIORITIES } from "@/features/filters/ast";
import { KIND_LABELS, PRIORITY_LABELS } from "@/features/filters/describe";
import { DELETED_PERSON } from "@/features/items/assignees";
import type {
  Filter_Deserialize,
  ItemPage_Serialize,
  ItemRow_Serialize,
  NodeId,
  PersonId,
  Person_Serialize,
  Predicate_Deserialize,
  Query_Deserialize,
  Status_Serialize,
} from "@/lib/bindings.gen";
import { ask, type CoreError } from "@/lib/core";
import { coreQueryKey } from "@/lib/query-client";

/** One section of a grouped list: the items whose value for the grouping key is `filter`'s. */
export type Group = { id: string; label: string; filter: Filter_Deserialize };

/** The most epics and tasks that are offered as groups when grouping by parent (`MAX_PAGE_LIMIT`). */
export const MAX_PARENT_GROUPS = 1000;

const predicate = (value: Predicate_Deserialize): Filter_Deserialize => ({
  type: "predicate",
  value,
});

export function statusGroups(statuses: readonly Status_Serialize[]): Group[] {
  return [
    ...statuses.map((status) => ({
      id: `status:${status.id}`,
      label: status.name,
      filter: predicate({ type: "status", statuses: [status.id] }),
    })),
    {
      id: "status:none",
      label: "No status",
      filter: {
        type: "not",
        value: predicate({ type: "status", statuses: statuses.map((status) => status.id) }),
      } satisfies Filter_Deserialize,
    },
  ];
}

/** A group for every person, deleted ones included (an item may still be assigned to one), then the unassigned. */
export function assigneeGroups(people: ReadonlyMap<PersonId, Person_Serialize>): Group[] {
  return [
    ...[...people.values()].map((person) => ({
      id: `assignee:${person.id}`,
      label: person.tombstone ? `${DELETED_PERSON} (${person.display_name})` : person.display_name,
      filter: predicate({ type: "assignee", people: [person.id] }),
    })),
    { id: "assignee:none", label: "Unassigned", filter: predicate({ type: "unassigned" }) },
  ];
}

export function priorityGroups(): Group[] {
  return [
    ...PRIORITIES.map((priority) => ({
      id: `priority:${priority}`,
      label: PRIORITY_LABELS[priority],
      filter: predicate({ type: "priority", priorities: [priority] }),
    })),
    { id: "priority:none", label: "No priority", filter: predicate({ type: "no_priority" }) },
  ];
}

export function kindGroups(): Group[] {
  return ITEM_KINDS.map((kind) => ({
    id: `kind:${kind}`,
    label: KIND_LABELS[kind],
    filter: predicate({ type: "kind", kinds: [kind] }),
  }));
}

/** The items directly under the project, then those under each epic and task that can hold some. */
export function parentGroups(projectId: NodeId, candidates: readonly ItemRow_Serialize[]): Group[] {
  return [
    {
      id: "parent:none",
      label: "No parent",
      filter: predicate({ type: "parent", parent: projectId }),
    },
    ...candidates.map(({ node }) => ({
      id: `parent:${node.id}`,
      label: `${node.key} ${node.title}`,
      filter: predicate({ type: "parent", parent: node.id }),
    })),
  ];
}

/**
 * The epics and tasks of a project in tree order, the candidates for the groups of "group by
 * parent"; read only while the list is grouped that way. A group has the parent's title, which the
 * core's rows do not carry for their parent.
 */
export function useParentCandidates(projectId: NodeId, enabled: boolean) {
  const query: Query_Deserialize = {
    type: "items",
    filter: {
      type: "and",
      value: [
        predicate({ type: "project", projects: [projectId] }),
        predicate({ type: "kind", kinds: ["epic", "task"] }),
      ],
    },
    sort: [{ key: { type: "rank" }, direction: "ascending" }],
    page: { limit: MAX_PARENT_GROUPS, offset: 0 },
  };
  return useQuery<ItemPage_Serialize, CoreError>({
    queryKey: coreQueryKey(query),
    queryFn: () => ask(query, "items"),
    enabled,
  });
}
