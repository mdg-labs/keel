import { useQueries } from "@tanstack/react-query";
import type {
  NodeId,
  Query_Deserialize,
  StatusId,
  Status_Serialize,
} from "@/lib/bindings.gen";
import { ask, type CoreError } from "@/lib/core";
import { coreQueryKey } from "@/lib/query-client";

/**
 * The items of a project shown with `status`, one counted page of one row. The `status` predicate
 * works on the shown status, so an item whose stored status was deleted is counted under its
 * fallback. Deleted items are counted too: a switch moves them with the rest, and the core asks for
 * a mapping of every status an item is shown with.
 */
function usageQuery(project: NodeId, status: StatusId): Query_Deserialize {
  return {
    type: "items",
    filter: {
      type: "and",
      value: [
        { type: "predicate", value: { type: "project", projects: [project] } },
        { type: "predicate", value: { type: "kind", kinds: ["epic", "task", "subtask"] } },
        { type: "predicate", value: { type: "status", statuses: [status] } },
      ],
    },
    page: { limit: 1, offset: 0 },
    include_deleted: true,
  };
}

/**
 * How many items of `project` each of `statuses` is shown on: one counted query per status. `used`
 * are the statuses with at least one item, in the order of `statuses`.
 */
export function useStatusUsage(
  project: NodeId,
  statuses: readonly Status_Serialize[],
): {
  isPending: boolean;
  error: CoreError | null;
  refetch: () => void;
  used: { status: Status_Serialize; count: number }[];
} {
  const results = useQueries({
    queries: statuses.map((status) => {
      const question = usageQuery(project, status.id);
      return {
        queryKey: coreQueryKey(question),
        queryFn: () => ask(question, "items"),
      };
    }),
  });
  return {
    isPending: results.some((result) => result.isPending),
    // `ask` only ever fails with a `CoreError`.
    error: (results.find((result) => result.error)?.error ?? null) as CoreError | null,
    refetch: () => {
      for (const result of results) {
        if (result.isError) void result.refetch();
      }
    },
    used: statuses.flatMap((status, index) => {
      const count = results[index]?.data?.total ?? 0;
      return count > 0 ? [{ status, count }] : [];
    }),
  };
}

/**
 * The status of the new workflow to start from for `from`: the one with the same name (compared
 * without case), else the first with the same category, else none.
 */
export function suggestStatus(
  from: Status_Serialize,
  candidates: readonly Status_Serialize[],
): StatusId | null {
  const name = from.name.trim().toLowerCase();
  return (
    candidates.find((candidate) => candidate.name.trim().toLowerCase() === name)?.id ??
    candidates.find((candidate) => candidate.category === from.category)?.id ??
    null
  );
}
