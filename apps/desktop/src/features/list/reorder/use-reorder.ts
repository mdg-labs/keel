import { useQueryClient } from "@tanstack/react-query";
import { useRef, useState } from "react";
import type { ItemRow_Serialize, Query_Deserialize } from "@/lib/bindings.gen";
import { CoreError, workspaceSwitches } from "@/lib/core";
import { CORE_QUERY_KEY } from "@/lib/query-client";
import { useCoreCommand } from "@/lib/use-core";
import type { Between } from "@/features/board/dnd/drop";

/**
 * A row dropped at a place of the list: it is shown right before `before`, `null` for the end of
 * the loaded rows. `after` is the row it was dropped right after (`null` for the start), which
 * keeps it there when more rows load while the drop is on its way: a place at the end of the
 * loaded rows is before the first row that is not loaded, not behind the rows that load later.
 */
export type Reorder = { id: string; before: string | null; after: string | null };

/**
 * The rows as they are shown while `reorder` is on its way: the dropped row is in its new place,
 * right before `before`. With no `before` it is right after `after` (the start for none), and at
 * the end only when that row is not among the rows either.
 */
export function applyReorder(
  rows: readonly ItemRow_Serialize[],
  reorder: Reorder | null,
): readonly ItemRow_Serialize[] {
  if (reorder === null) return rows;
  const moved = rows.find((row) => row.node.id === reorder.id);
  if (!moved) return rows;
  const rest = rows.filter((row) => row !== moved);
  let at: number;
  if (reorder.before !== null) {
    at = rest.findIndex((row) => row.node.id === reorder.before);
  } else if (reorder.after === null) {
    at = 0;
  } else {
    const above = rest.findIndex((row) => row.node.id === reorder.after);
    at = above < 0 ? -1 : above + 1;
  }
  if (at < 0) return [...rest, moved];
  return [...rest.slice(0, at), moved, ...rest.slice(at)];
}

function readsItems(key: readonly unknown[]): boolean {
  return (key[1] as Query_Deserialize | undefined)?.type === "items";
}

/**
 * Sends a drop to the core as one `ReorderItem` and keeps what the list shows of it. `pending` is
 * the drop from the moment it is sent until the list has been read again, or until the core
 * refused it: the list shows the row in its new place for that long and in its old one after a
 * refusal, with `error` holding the core's message. The neighbours may be a function that reads
 * them (`neighbours`); a read that fails is a refusal. A read or a command that fails after the
 * workspace was switched is about a row of the workspace that was left: nothing more is sent, and
 * the row is back where it was without an error, since the workspace that is open now has
 * nothing to say about it.
 */
export function useReorder() {
  const command = useCoreCommand();
  const client = useQueryClient();
  const [pending, setPending] = useState<Reorder | null>(null);
  const [error, setError] = useState<string | null>(null);
  const sending = useRef(false);

  async function send(reorder: Reorder, between: Between | (() => Promise<Between>)) {
    if (sending.current) return;
    sending.current = true;
    setError(null);
    setPending(reorder);
    const switches = workspaceSwitches();
    try {
      try {
        const named = typeof between === "function" ? await between() : between;
        if (switches !== workspaceSwitches()) return;
        await command.mutateAsync({ type: "reorder_item", id: reorder.id, between: named });
      } catch (failure) {
        setPending(null);
        if (switches !== workspaceSwitches()) return;
        // A read-only refusal and an unknown outcome have their own toast (`execute`).
        if (!(failure instanceof CoreError && (failure.readOnly || failure.outcomeUnknown))) {
          setError(failure instanceof Error ? failure.message : String(failure));
        }
        return;
      }
      // The core reports the change through `core-changed`, which refetches the list; the drop is
      // shown until it has been read, so the row does not jump back for a moment.
      await client.refetchQueries({
        queryKey: [CORE_QUERY_KEY],
        type: "active",
        predicate: (query) => readsItems(query.queryKey),
      });
    } finally {
      setPending(null);
      sending.current = false;
    }
  }

  return { pending, error, send, dismissError: () => setError(null) };
}
