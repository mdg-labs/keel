import { useQueryClient } from "@tanstack/react-query";
import { useSyncExternalStore } from "react";
import type { WorkspaceInfo_Serialize } from "@/lib/bindings.gen";
import { CoreError } from "@/lib/core";
import { WORKSPACE_INFO_KEY } from "@/lib/use-core";

/**
 * Why the open workspace cannot be changed, in the words a refused command is answered with, or
 * `null` when it can. It reads the cached `workspace_info` as `useReadOnly` does.
 */
export function useReadOnlyReason(): string | null {
  const cache = useQueryClient().getQueryCache();
  return useSyncExternalStore(
    (notify) => cache.subscribe(notify),
    () => {
      const info = cache.find<WorkspaceInfo_Serialize>({
        queryKey: WORKSPACE_INFO_KEY,
        exact: true,
      })?.state.data;
      return info?.read_only
        ? CoreError.readOnlyWorkspace(info.older_writer, info.damaged_snapshot).message
        : null;
    },
  );
}
