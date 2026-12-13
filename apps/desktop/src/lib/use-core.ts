import {
  type QueryClient,
  useMutation,
  type UseMutationResult,
  useQuery,
  useQueryClient,
  type UseQueryResult,
} from "@tanstack/react-query";
import { useEffect, useRef, useSyncExternalStore } from "react";
import type {
  Command_Deserialize,
  Executed_Serialize,
  Query_Deserialize,
  SyncedFolder,
  WorkspaceInfo_Serialize,
} from "./bindings.gen";
import {
  type Answer,
  type AnswerKind,
  ask,
  type CoreError,
  dataDirHazard,
  execute,
  onWorkspaceClosed,
  workspaceInfo,
  workspaceSwitches,
} from "./core";
import { CORE_QUERY_KEY, coreQueryKey } from "./query-client";

/** The key of the open workspace and the person the app acts as in it (`useWorkspaceInfo`). */
export const WORKSPACE_INFO_KEY = ["workspace-info"] as const;

/** The key of the queries about the workspaces of the data folder (`features/workspaces`). */
export const WORKSPACES_KEY = ["workspaces"] as const;

/** The key of the check whether the data folder lies in a synced folder (`useDataDirHazard`). */
export const DATA_DIR_HAZARD_KEY = ["data-dir-hazard"] as const;

/**
 * Reads from the core: the answer of `question`, of the kind the query is documented to give.
 * The answer is cached under the query and refetched when `core-changed` names an entity it
 * depends on (`core-events.ts`). A failed read has `error`, never an empty `data`.
 */
export function useCoreQuery<K extends AnswerKind>(
  question: Query_Deserialize,
  kind: K,
): UseQueryResult<Answer<K>, CoreError> {
  return useQuery<Answer<K>, CoreError>({
    queryKey: coreQueryKey(question),
    queryFn: () => ask(question, kind),
  });
}

/**
 * Writes to the core: `mutate(command)` runs one core command. Nothing is refetched here; the
 * core reports what the command changed through `core-changed`. The inverse the core answers with
 * is kept for undo by `execute` (`onCommandExecuted`, `features/undo`), so every command sent
 * through here is recorded.
 */
export function useCoreCommand(): UseMutationResult<
  Executed_Serialize,
  CoreError,
  Command_Deserialize
> {
  return useMutation<Executed_Serialize, CoreError, Command_Deserialize>({
    mutationFn: execute,
  });
}

/**
 * The open workspace and the person the app acts as. A start that failed stays failed until it is
 * asked to run again, so every load after a failed one asks for a new start (`refetch`).
 *
 * A request that is answered as a closed workspace fails this query too, so that the window shows
 * the workspace's error, whatever the cache holds, and its retry asks for a new start. Every core
 * query is asked again once a new start has opened the workspace, since what they hold is the
 * answer of the closed one.
 */
export function useWorkspaceInfo(): UseQueryResult<WorkspaceInfo_Serialize, CoreError> {
  const client = useQueryClient();
  const failed = useRef(false);
  const closed = useRef<{ error: CoreError; switches: number } | null>(null);

  useEffect(
    () =>
      onWorkspaceClosed((error) => {
        closed.current = { error, switches: workspaceSwitches() };
        void client.invalidateQueries({ queryKey: WORKSPACE_INFO_KEY });
      }),
    [client],
  );

  return useQuery<WorkspaceInfo_Serialize, CoreError>({
    queryKey: WORKSPACE_INFO_KEY,
    queryFn: async () => {
      const reported = closed.current;
      closed.current = null;
      // A report that is older than the last switch is about the workspace that was left.
      if (reported && reported.switches === workspaceSwitches()) {
        // The failure is reported once: the next load, the window's retry, asks for a new start.
        failed.current = true;
        throw reported.error;
      }
      const restarting = failed.current;
      try {
        const info = await workspaceInfo(restarting);
        failed.current = false;
        if (restarting) void client.invalidateQueries({ queryKey: [CORE_QUERY_KEY] });
        return info;
      } catch (error) {
        failed.current = true;
        throw error;
      }
    },
  });
}

/**
 * Whether the workspace is open, read from the state of the query `useWorkspaceInfo` runs. It
 * observes nothing, so it can never replace that query's function or start a fetch of its own.
 */
export function useWorkspaceOpen(): boolean {
  const cache = useQueryClient().getQueryCache();
  return useSyncExternalStore(
    (notify) => cache.subscribe(notify),
    () => cache.find({ queryKey: WORKSPACE_INFO_KEY, exact: true })?.state.status === "success",
  );
}

/**
 * Makes the app show the workspace `info` that was just opened in place of the one that was
 * open: `["workspace-info"]` describes the new workspace, and every core query and the list of
 * workspaces start over, so that no view keeps an answer of the one that was left. A view that is
 * on screen asks again. A load of the workspace info that was started before is dropped.
 */
export async function showOpenedWorkspace(
  client: QueryClient,
  info: WorkspaceInfo_Serialize,
): Promise<void> {
  await client.cancelQueries({ queryKey: WORKSPACE_INFO_KEY });
  client.setQueryData(WORKSPACE_INFO_KEY, info);
  // Not awaited: a reset ends when the views on screen have asked again.
  void client.resetQueries({ queryKey: [CORE_QUERY_KEY] });
  void client.resetQueries({ queryKey: WORKSPACES_KEY });
}

/**
 * The synced folder the data folder lies in, or `null`. The data folder does not change while
 * the app runs, so the check runs once; a failed check has `error` and is not retried.
 */
export function useDataDirHazard(): UseQueryResult<SyncedFolder | null, CoreError> {
  return useQuery<SyncedFolder | null, CoreError>({
    queryKey: DATA_DIR_HAZARD_KEY,
    queryFn: dataDirHazard,
  });
}
