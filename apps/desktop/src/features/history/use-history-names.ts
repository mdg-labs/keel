import { useMemo } from "react";
import type {
  FieldDef_Serialize,
  Person_Serialize,
  Status_Serialize,
  Workflow_Serialize,
} from "@/lib/bindings.gen";
import { useCoreQuery } from "@/lib/use-core";

/** Shown in place of a name while the list that holds it loads. */
export const NAME_PLACEHOLDER = "…";

/** What one list of entities is: loading, failed, or the entities by ID. */
type Source<T> =
  | { state: "pending" }
  | { state: "failed" }
  | { state: "ready"; byId: ReadonlyMap<string, T> };

export type FieldLookup =
  | { state: "pending" }
  | { state: "unknown" }
  | { state: "known"; field: FieldDef_Serialize };

/**
 * Resolves the IDs an entry holds to names, deleted entities included (a deleted one is marked).
 * An ID that is in no list reads as unknown, and a list that has not loaded reads as the
 * placeholder, never as the raw ID.
 */
export type HistoryNames = {
  status(id: string): string;
  workflow(id: string): string;
  person(id: string): string;
  field(id: string): FieldLookup;
};

const deleted = (name: string, tombstoned: boolean) => (tombstoned ? `${name} (deleted)` : name);

function resolve<T extends { tombstone: unknown }>(
  source: Source<T>,
  id: string,
  nameOf: (found: T) => string,
  unknown: string,
): string {
  if (source.state === "pending") return NAME_PLACEHOLDER;
  if (source.state === "failed") return unknown;
  const found = source.byId.get(id);
  return found ? deleted(nameOf(found), found.tombstone !== null) : unknown;
}

export type NameSources = {
  statuses: Source<Status_Serialize>;
  workflows: Source<Workflow_Serialize>;
  people: Source<Person_Serialize>;
  fields: Source<FieldDef_Serialize>;
};

export function makeNames(sources: NameSources): HistoryNames {
  return {
    status: (id) => resolve(sources.statuses, id, (status) => status.name, "unknown status"),
    workflow: (id) => resolve(sources.workflows, id, (flow) => flow.name, "unknown workflow"),
    person: (id) => resolve(sources.people, id, (person) => person.display_name, "unknown person"),
    field: (id) => {
      const { fields } = sources;
      if (fields.state === "pending") return { state: "pending" };
      const field = fields.state === "ready" ? fields.byId.get(id) : undefined;
      return field ? { state: "known", field } : { state: "unknown" };
    },
  };
}

function useSource<T extends { id: string }>(
  data: T[] | undefined,
  isError: boolean,
): Source<T> {
  return useMemo(() => {
    if (data) return { state: "ready", byId: new Map(data.map((entry) => [entry.id, entry])) };
    return isError ? { state: "failed" } : { state: "pending" };
  }, [data, isError]);
}

/**
 * The names an entry's IDs resolve to: the statuses of every workflow, the people and the custom
 * fields with their options, deleted ones included. `failed` is true when a list could not be
 * loaded (the entries still render, with "unknown" in place of its names) and `retry` asks for
 * the failed lists again.
 */
export function useHistoryNames(): { names: HistoryNames; failed: boolean; retry: () => void } {
  const workflows = useCoreQuery({ type: "list_workflows", include_deleted: true }, "workflows");
  const people = useCoreQuery({ type: "list_people", include_deleted: true }, "people");
  const fields = useCoreQuery({ type: "list_fields", project: null, include_deleted: true }, "fields");

  const workflowSource = useSource(workflows.data, workflows.isError);
  const peopleSource = useSource(people.data, people.isError);
  const fieldSource = useSource(fields.data, fields.isError);
  const statusSource = useMemo((): Source<Status_Serialize> => {
    if (workflowSource.state !== "ready") return workflowSource;
    const byId = new Map<string, Status_Serialize>();
    for (const flow of workflowSource.byId.values()) {
      for (const status of flow.statuses) byId.set(status.id, status);
    }
    return { state: "ready", byId };
  }, [workflowSource]);

  const names = useMemo(
    () =>
      makeNames({
        statuses: statusSource,
        workflows: workflowSource,
        people: peopleSource,
        fields: fieldSource,
      }),
    [statusSource, workflowSource, peopleSource, fieldSource],
  );

  return {
    names,
    failed: workflows.isError || people.isError || fields.isError,
    retry: () => {
      if (workflows.isError) void workflows.refetch();
      if (people.isError) void people.refetch();
      if (fields.isError) void fields.refetch();
    },
  };
}
