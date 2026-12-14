import { useQuery } from "@tanstack/react-query";
import type { ItemKind } from "@/components/marks";
import { ITEM_KINDS, PRIORITIES } from "@/features/filters/ast";
import { KIND_LABELS, PRIORITY_LABELS } from "@/features/filters/describe";
import { DELETED_PERSON } from "@/features/items/assignees";
import type {
  Filter_Deserialize,
  ItemPage_Serialize,
  ItemRow_Serialize,
  NodeId,
  NodeKind,
  PersonId,
  Person_Serialize,
  Predicate_Deserialize,
  Priority,
  Query_Deserialize,
  StatusId,
  Status_Serialize,
} from "@/lib/bindings.gen";
import { ask, type CoreError } from "@/lib/core";
import { coreQueryKey } from "@/lib/query-client";

/** What a group shows before its name: the mark of the value it groups by. */
export type GroupMark =
  | { type: "status"; status: Status_Serialize }
  | { type: "priority"; priority: Priority | null }
  | { type: "person"; person: { id: string; name: string; initials?: string } | null }
  | { type: "kind"; kind: ItemKind };

/** What an item added from a group starts with, so that it lands in the group. */
export type CreatePreset = {
  kind?: NodeKind;
  parent?: NodeId;
  status?: StatusId;
  priority?: Priority;
  assignees?: PersonId[];
};

/** One section of a grouped list: the items whose value for the grouping key is `filter`'s. */
export type Group = {
  id: string;
  label: string;
  filter: Filter_Deserialize;
  mark?: GroupMark;
  /**
   * Whether the quick add, which creates a task under the project, can create an item that belongs
   * to this group. A group for which it cannot offers no add row and no add button: a subtask has
   * to sit under a task, a deleted person cannot be assigned, and an item created with no status
   * gets the workflow's first one.
   */
  takesNewItems: boolean;
  /**
   * What the quick add sets on top of its defaults so that the item lands in the group; nothing for
   * a group the defaults already put it in ("Unassigned", "No priority", "No parent").
   */
  preset?: CreatePreset;
};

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
      mark: { type: "status", status } satisfies GroupMark,
      takesNewItems: true,
      preset: { status: status.id },
    })),
    {
      id: "status:none",
      label: "No status",
      filter: {
        type: "not",
        value: predicate({ type: "status", statuses: statuses.map((status) => status.id) }),
      } satisfies Filter_Deserialize,
      takesNewItems: false,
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
      mark: {
        type: "person",
        person: person.tombstone
          ? { id: person.id, name: DELETED_PERSON, initials: "?" }
          : { id: person.id, name: person.display_name },
      } satisfies GroupMark,
      takesNewItems: !person.tombstone,
      preset: person.tombstone ? undefined : { assignees: [person.id] },
    })),
    {
      id: "assignee:none",
      label: "Unassigned",
      filter: predicate({ type: "unassigned" }),
      mark: { type: "person", person: null } satisfies GroupMark,
      takesNewItems: true,
    },
  ];
}

export function priorityGroups(): Group[] {
  return [
    ...PRIORITIES.map((priority) => ({
      id: `priority:${priority}`,
      label: PRIORITY_LABELS[priority],
      filter: predicate({ type: "priority", priorities: [priority] }),
      mark: { type: "priority", priority } satisfies GroupMark,
      takesNewItems: true,
      preset: { priority },
    })),
    {
      id: "priority:none",
      label: "No priority",
      filter: predicate({ type: "no_priority" }),
      mark: { type: "priority", priority: null } satisfies GroupMark,
      takesNewItems: true,
    },
  ];
}

export function kindGroups(): Group[] {
  return ITEM_KINDS.map((kind) => ({
    id: `kind:${kind}`,
    label: KIND_LABELS[kind],
    filter: predicate({ type: "kind", kinds: [kind] }),
    mark: { type: "kind", kind } satisfies GroupMark,
    // A subtask cannot sit directly under the project, where the quick add creates its item.
    takesNewItems: kind !== "subtask",
    preset: { kind },
  }));
}

/** The items directly under the project, then those under each epic and task that can hold some. */
export function parentGroups(projectId: NodeId, candidates: readonly ItemRow_Serialize[]): Group[] {
  return [
    {
      id: "parent:none",
      label: "No parent",
      filter: predicate({ type: "parent", parent: projectId }),
      takesNewItems: true,
    },
    ...candidates.map(({ node }) => ({
      id: `parent:${node.id}`,
      label: `${node.key} ${node.title}`,
      filter: predicate({ type: "parent", parent: node.id }),
      takesNewItems: true,
      // An item goes under a task as a subtask, and under an epic as a task.
      preset: { parent: node.id, kind: node.kind === "task" ? ("subtask" as const) : ("task" as const) },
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
