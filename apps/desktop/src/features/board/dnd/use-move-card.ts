import { useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import type { Query_Deserialize } from "@/lib/bindings.gen";
import { CoreError } from "@/lib/core";
import { CORE_QUERY_KEY } from "@/lib/query-client";
import { useCoreCommand } from "@/lib/use-core";
import { type Between, dropCommand, type Move } from "./drop";

/**
 * How a send ended: the core made the move, the core (or the read of the neighbours) refused it
 * with `message` (none for a read-only refusal, which has its toast), or another move was still
 * on its way and nothing was sent.
 */
export type MoveOutcome =
  | { type: "moved" }
  | { type: "refused"; message: string | null }
  | { type: "busy" };

function readsItems(key: readonly unknown[]): boolean {
  return (key[1] as Query_Deserialize | undefined)?.type === "items";
}

/**
 * Sends a drop to the core, one command for it (so that one undo takes it back), and keeps what
 * the board shows of it. `pending` is the move from the moment it is sent until the columns have
 * been read again, or until the core refused it: the columns show the card in its new place for
 * that long and in its old one after a refusal, with `error` holding the core's message. The
 * neighbours may be a function that reads them (`neighbours`); a read that fails is a refusal.
 * `onMoved` runs once the core has made a move to another column, for what depends on the new
 * status (the filters may hide the card now). `send` answers how it ended.
 */
export function useMoveCard(onMoved: (move: Move) => void) {
  const command = useCoreCommand();
  const client = useQueryClient();
  const [pending, setPending] = useState<Move | null>(null);
  const [error, setError] = useState<string | null>(null);

  async function send(
    move: Move,
    between: Between | (() => Promise<Between>),
  ): Promise<MoveOutcome> {
    if (pending !== null) return { type: "busy" };
    setError(null);
    setPending(move);
    try {
      const named = typeof between === "function" ? await between() : between;
      await command.mutateAsync(dropCommand(move, named));
    } catch (failure) {
      setPending(null);
      // A read-only refusal has its own toast (`execute`).
      if (failure instanceof CoreError && failure.readOnly) return { type: "refused", message: null };
      const message = failure instanceof Error ? failure.message : String(failure);
      setError(message);
      return { type: "refused", message };
    }
    try {
      if (move.from !== move.to) onMoved(move);
      // The core reports the change through `core-changed`, which refetches the columns; the move
      // is shown until they have been read, so the card does not jump back for a moment.
      await client.refetchQueries({
        queryKey: [CORE_QUERY_KEY],
        type: "active",
        predicate: (query) => readsItems(query.queryKey),
      });
    } finally {
      setPending(null);
    }
    return { type: "moved" };
  }

  return {
    pending,
    error,
    send,
    dismissError: () => setError(null),
  };
}
