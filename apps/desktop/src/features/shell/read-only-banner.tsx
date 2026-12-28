import { useQueryClient } from "@tanstack/react-query";
import { useSyncExternalStore } from "react";
import type { Client, WorkspaceInfo_Serialize } from "@/lib/bindings.gen";
import { olderWriterMessage } from "@/lib/core";
import { useReadOnly } from "@/lib/read-only";
import { WORKSPACE_INFO_KEY } from "@/lib/use-core";
import { NoticeStrip } from "./notice-strip";

/** The older Keel that keeps the workspace read-only, read from the cache as `useReadOnly` does. */
function useOlderWriter(): Client | undefined {
  const cache = useQueryClient().getQueryCache();
  return useSyncExternalStore(
    (notify) => cache.subscribe(notify),
    () =>
      cache.find<WorkspaceInfo_Serialize>({ queryKey: WORKSPACE_INFO_KEY, exact: true })?.state.data
        ?.older_writer,
  );
}

/** Tells that the open workspace can be read and not changed; nothing for a writable one. */
export function ReadOnlyBanner() {
  const readOnly = useReadOnly();
  const olderWriter = useOlderWriter();
  if (!readOnly) return null;
  return (
    <NoticeStrip>
      <strong className="font-medium">This workspace is read-only</strong>{" "}
      <span className="text-muted-foreground">
        {olderWriter
          ? olderWriterMessage(olderWriter)
          : "It was written by a newer version of Keel. You can read it here; changes are refused."}
      </span>
    </NoticeStrip>
  );
}
