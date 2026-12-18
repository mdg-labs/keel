import { type QueryClient, useQueryClient } from "@tanstack/react-query";
import { type RefObject, useEffect, useRef } from "react";
import { toastManager } from "@/components/ui/toast";
import { CORE_QUERY_KEY } from "@/lib/query-client";

/**
 * Reads again what `reads` selects of the active core queries. `null` when every read was
 * answered, else why one was not: `refetchQueries` alone resolves whatever the reads did, so a
 * change the core made is told apart from the items drawn after it only here.
 */
export async function refetchConfirmed(
  client: QueryClient,
  reads: (key: readonly unknown[]) => boolean,
): Promise<string | null> {
  try {
    await client.refetchQueries(
      { queryKey: [CORE_QUERY_KEY], type: "active", predicate: (query) => reads(query.queryKey) },
      { throwOnError: true },
    );
    return null;
  } catch (failure) {
    return failure instanceof Error ? failure.message : String(failure);
  }
}

/**
 * Shows that a change the core accepted could not be read back, and stays until it is dismissed or
 * `retry` brings the items; a retry that fails shows the toast again.
 */
export function offerRetry({
  title,
  message,
  retry,
}: {
  title: string;
  message: string;
  /** Reads the items again; resolves with why it could not, or `null`. */
  retry: () => Promise<string | null>;
}) {
  const toast = toastManager.add({
    type: "error",
    title,
    description: message,
    timeout: 0,
    actionProps: {
      children: "Retry",
      onClick: () => {
        toastManager.close(toast);
        void retry().then((again) => {
          if (again !== null) offerRetry({ title, message: again, retry });
        });
      },
    },
  });
}

/**
 * Calls `confirmed` when a read of the items succeeds while `kept` is set and none of the active
 * reads `reads` selects is left failed: a read that brings the items by any route (the refresh
 * after an Undo, a refetch on focus) replaces what is drawn of a change whose own refresh failed.
 */
export function useConfirmedByRead(
  reads: (key: readonly unknown[]) => boolean,
  kept: RefObject<boolean>,
  confirmed: () => void,
) {
  const client = useQueryClient();
  const latest = useRef({ reads, confirmed });
  useEffect(() => {
    latest.current = { reads, confirmed };
  });
  useEffect(
    () =>
      client.getQueryCache().subscribe((event) => {
        if (!kept.current || event.type !== "updated" || event.action.type !== "success") return;
        const { reads: selects, confirmed: confirm } = latest.current;
        if (!selects(event.query.queryKey)) return;
        const failed = client
          .getQueryCache()
          .findAll({ queryKey: [CORE_QUERY_KEY], type: "active", predicate: (query) => selects(query.queryKey) })
          .some((query) => query.state.status === "error");
        if (!failed) confirm();
      }),
    [client, kept],
  );
}
