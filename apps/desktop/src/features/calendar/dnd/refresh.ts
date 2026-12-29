import { type QueryClient, useQueryClient } from "@tanstack/react-query";
import { type RefObject, useEffect, useRef } from "react";
import { toastManager } from "@/components/ui/toast";
import type { Query_Deserialize } from "@/lib/bindings.gen";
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

const typeOf = (key: readonly unknown[]) => (key[1] as Query_Deserialize | undefined)?.type;

/**
 * Watches the core's reads while a change the core made has not been read back, by whatever route a
 * read comes (the refresh after an Undo, a retry of a failed read).
 *
 * `replaced` is called while `kept` is set and a read of the items succeeds with no active read of
 * the items left failed: the items as read take the place of what is kept drawn over them, also
 * when another of the reads fails. `confirmed` is called while `unconfirmed` is set and a read
 * succeeds with none of the active reads `reads` selects left failed; what is still kept is
 * `replaced` then as well.
 */
export function useConfirmedByRead(
  reads: (key: readonly unknown[]) => boolean,
  kept: RefObject<boolean>,
  unconfirmed: RefObject<boolean>,
  on: { replaced: () => void; confirmed: () => void },
) {
  const client = useQueryClient();
  const latest = useRef({ reads, on });
  useEffect(() => {
    latest.current = { reads, on };
  });
  useEffect(
    () =>
      client.getQueryCache().subscribe((event) => {
        if (!kept.current && !unconfirmed.current) return;
        if (event.type !== "updated" || event.action.type !== "success") return;
        const { reads: selects, on: call } = latest.current;
        if (!selects(event.query.queryKey)) return;
        const failed = client
          .getQueryCache()
          .findAll({ queryKey: [CORE_QUERY_KEY], type: "active", predicate: (query) => selects(query.queryKey) })
          .filter((query) => query.state.status === "error");
        const itemsRead =
          typeOf(event.query.queryKey) === "items" && !failed.some((query) => typeOf(query.queryKey) === "items");
        if (kept.current && (itemsRead || failed.length === 0)) call.replaced();
        if (unconfirmed.current && failed.length === 0) call.confirmed();
      }),
    [client, kept, unconfirmed],
  );
}
