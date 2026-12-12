import {
  useMutation,
  type UseMutationResult,
  useQuery,
  type UseQueryResult,
} from "@tanstack/react-query";
import { useRef } from "react";
import type {
  Command_Deserialize,
  Executed_Serialize,
  Query_Deserialize,
  WorkspaceInfo_Serialize,
} from "./bindings.gen";
import { type Answer, type AnswerKind, ask, type CoreError, execute, workspaceInfo } from "./core";
import { coreQueryKey } from "./query-client";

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
 * core reports what the command changed through `core-changed`.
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
 */
export function useWorkspaceInfo(): UseQueryResult<WorkspaceInfo_Serialize, CoreError> {
  const failed = useRef(false);
  return useQuery<WorkspaceInfo_Serialize, CoreError>({
    queryKey: ["workspace-info"],
    queryFn: async () => {
      try {
        return await workspaceInfo(failed.current);
      } catch (error) {
        failed.current = true;
        throw error;
      }
    },
  });
}
