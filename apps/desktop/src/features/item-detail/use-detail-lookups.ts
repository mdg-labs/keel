import { useMemo } from "react";
import type {
  NodeId,
  PersonId,
  Person_Serialize,
  Status_Serialize,
  Workflow_Serialize,
} from "@/lib/bindings.gen";
import type { CoreError } from "@/lib/core";
import { useCoreQuery } from "@/lib/use-core";

/**
 * What the properties of an item are chosen from: the workflow of the item's project and every
 * person of the workspace, deleted ones included so that an assignee who was deleted still resolves.
 */
export function useDetailLookups(projectId: NodeId): {
  isPending: boolean;
  /** Every lookup has been read at least once, so the values below are the core's, if not the latest. */
  loaded: boolean;
  error: CoreError | null;
  refetch: () => void;
  workflow: Workflow_Serialize | null;
  statuses: Status_Serialize[];
  people: ReadonlyMap<PersonId, Person_Serialize>;
} {
  const project = useCoreQuery({ type: "get_project", id: projectId }, "project");
  const workflows = useCoreQuery({ type: "list_workflows", include_deleted: true }, "workflows");
  const people = useCoreQuery({ type: "list_people", include_deleted: true }, "people");

  const workflow = useMemo(
    () =>
      workflows.data?.find((candidate) => candidate.id === project.data?.workflow) ?? null,
    [workflows.data, project.data],
  );
  const statuses = useMemo(
    () =>
      (workflow?.statuses ?? [])
        .filter((status) => !status.tombstone)
        .sort((a, b) => (a.rank < b.rank ? -1 : a.rank > b.rank ? 1 : 0)),
    [workflow],
  );
  const personById = useMemo(
    () => new Map((people.data ?? []).map((person) => [person.id, person])),
    [people.data],
  );

  return {
    isPending: project.isPending || workflows.isPending || people.isPending,
    loaded: project.data !== undefined && workflows.data !== undefined && people.data !== undefined,
    error: project.error ?? workflows.error ?? people.error,
    refetch: () => {
      if (project.isError) void project.refetch();
      if (workflows.isError) void workflows.refetch();
      if (people.isError) void people.refetch();
    },
    workflow,
    statuses,
    people: personById,
  };
}
