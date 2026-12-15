import { useQueries } from "@tanstack/react-query";
import type {
  Command_Deserialize,
  Executed_Serialize,
  Node_Serialize,
  Query_Deserialize,
  SavedView_Serialize,
  ViewScope,
} from "@/lib/bindings.gen";
import { ask, CoreError } from "@/lib/core";
import { coreQueryKey } from "@/lib/query-client";
import { useCoreCommand } from "@/lib/use-core";

/** The views of one scope, in the order the core gives them: by rank, then by ID. */
export type ScopeViews = { scope: ViewScope; views: SavedView_Serialize[] };

export type ScopedViews =
  | { status: "pending" }
  | { status: "error"; error: CoreError; retry: () => void }
  | { status: "success"; scopes: ScopeViews[] };

/**
 * The saved views of the workspace and of each of `projects`, one read for each scope (a read
 * answers the views of one scope), the workspace first. Pending until `projects` is known and
 * every scope has answered, and an error when any of them failed: a scope that is missing from
 * the answer is never shown as one without views. With `includeDeleted` the deleted ones are
 * among them.
 */
export function useScopedViews(
  projects: readonly Node_Serialize[] | undefined,
  includeDeleted: boolean,
): ScopedViews {
  const scopes: ViewScope[] = projects
    ? [{ type: "workspace" }, ...projects.map((project) => ({ type: "project" as const, project: project.id }))]
    : [];
  const results = useQueries({
    queries: scopes.map((scope) => {
      const question: Query_Deserialize = {
        type: "list_views",
        scope: scope.type === "project" ? scope.project : null,
        include_deleted: includeDeleted,
      };
      return {
        queryKey: coreQueryKey(question),
        queryFn: () => ask(question, "views"),
      };
    }),
  });
  if (projects === undefined) return { status: "pending" };
  // A scope that was read before and fails to refresh keeps the views it has.
  const failed = results.find((result) => result.isError && result.data === undefined);
  if (failed?.error) {
    return {
      status: "error",
      error: failed.error as CoreError,
      retry: () => {
        for (const result of results) if (result.isError && result.data === undefined) void result.refetch();
      },
    };
  }
  if (results.some((result) => result.data === undefined)) return { status: "pending" };
  return {
    status: "success",
    scopes: scopes.map((scope, at) => ({ scope, views: results[at]?.data?.views ?? [] })),
  };
}

/**
 * Runs the view commands. A workspace that is read-only refuses every command: `execute` has shown
 * the toast for it, and the call gives `null`; any other failure is thrown for the caller to place.
 */
export function useViewCommand() {
  const command = useCoreCommand();
  return {
    isPending: command.isPending,
    async run(next: Command_Deserialize): Promise<Executed_Serialize | null> {
      try {
        return await command.mutateAsync(next);
      } catch (failure) {
        if (failure instanceof CoreError && failure.readOnly) return null;
        throw failure;
      }
    },
  };
}
