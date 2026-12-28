import { useQueryClient } from "@tanstack/react-query";
import { useSyncExternalStore } from "react";
import type { WorkspaceInfo_Serialize } from "./bindings.gen";
import { WORKSPACE_INFO_KEY } from "./use-core";

/**
 * Whether the open workspace is read-only (written by a newer Keel, or held back from being
 * upgraded by an older one that had it open): the controls that change it are disabled then. It
 * reads the cached `workspace_info` without observing it, as
 * `useWorkspaceOpen` does, so it never starts a fetch, and follows the cache when a switch or a
 * retry replaces the info. It is `false` while nothing is cached: the shell renders no routed
 * content before the info is there.
 */
export function useReadOnly(): boolean {
  const cache = useQueryClient().getQueryCache();
  return useSyncExternalStore(
    (notify) => cache.subscribe(notify),
    () =>
      cache.find<WorkspaceInfo_Serialize>({ queryKey: WORKSPACE_INFO_KEY, exact: true })?.state.data
        ?.read_only === true,
  );
}
