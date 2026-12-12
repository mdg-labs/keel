import { useMemo } from "react";
import type { PersonId, Person_Serialize, StatusId, Status_Serialize } from "@/lib/bindings.gen";
import type { CoreError } from "@/lib/core";
import { useCoreQuery } from "@/lib/use-core";

/**
 * What an item row refers to by ID: the statuses of every workflow and the people of the
 * workspace, deleted ones included, so that a row that points at a deleted one still resolves.
 */
export function useItemLookups(): {
  isPending: boolean;
  error: CoreError | null;
  refetch: () => void;
  statuses: ReadonlyMap<StatusId, Status_Serialize>;
  people: ReadonlyMap<PersonId, Person_Serialize>;
} {
  const workflows = useCoreQuery({ type: "list_workflows", include_deleted: true }, "workflows");
  const people = useCoreQuery({ type: "list_people", include_deleted: true }, "people");

  const statuses = useMemo(() => {
    const byId = new Map<StatusId, Status_Serialize>();
    for (const workflow of workflows.data ?? []) {
      for (const status of workflow.statuses) byId.set(status.id, status);
    }
    return byId;
  }, [workflows.data]);
  const personById = useMemo(
    () => new Map((people.data ?? []).map((person) => [person.id, person])),
    [people.data],
  );

  return {
    isPending: workflows.isPending || people.isPending,
    error: workflows.error ?? people.error,
    refetch: () => {
      if (workflows.isError) void workflows.refetch();
      if (people.isError) void people.refetch();
    },
    statuses,
    people: personById,
  };
}
