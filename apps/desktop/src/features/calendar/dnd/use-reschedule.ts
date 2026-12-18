import { useQueryClient } from "@tanstack/react-query";
import { useLayoutEffect, useRef, useState } from "react";
import { toastManager } from "@/components/ui/toast";
import { announceDestructive } from "@/features/undo/announce";
import type { ItemRow_Serialize, Query_Deserialize } from "@/lib/bindings.gen";
import { CoreError, workspaceSwitches } from "@/lib/core";
import { CORE_QUERY_KEY } from "@/lib/query-client";
import { useReadOnly } from "@/lib/read-only";
import { useCoreCommand } from "@/lib/use-core";
import {
  type Change,
  type ChipCommand,
  type Dates,
  changeOf,
  datesText,
  keyGesture,
} from "./drop";
import { type KeyEnd, type Press, useKeyQueue, useSendTurn } from "./send-turn";

/**
 * How a send ended: the core made the change, the core refused it with `message` (none for a
 * read-only refusal, which has its toast), or another change was still on its way and nothing was
 * sent.
 */
export type Outcome = Sent | { type: "busy" };

type Sent = { type: "done" } | { type: "refused"; message: string | null };

/** A key of a chip, waiting for its turn. */
type ChipPress = Press & { command: ChipCommand };

/** The change that is on its way: the item and the dates the calendar shows it on until the answer is read. */
export type Pending = { id: string; dates: Dates };

function readsItems(key: readonly unknown[]): boolean {
  return (key[1] as Query_Deserialize | undefined)?.type === "items";
}

const SWITCHED = "The workspace was switched before the change was sent.";

/**
 * Sends a change of an item's dates to the core, one `UpdateItem` for it, so that one undo takes it
 * back, and keeps what the calendar shows of it. `pending` is the change from the moment it is
 * sent until the items have been read again, or until the core refused it: the calendar draws the
 * item on its new days for that long and on its old ones after a refusal, which is shown as a
 * toast with the core's message. An accepted change gets a toast that offers Undo. A command that
 * fails after the workspace was switched is about the workspace that was left, so it says nothing
 * over the one that is open now. `rowOf` reads an item as the core last answered it; `announce`
 * tells assistive technology what a key did.
 *
 * A pointer drop is not picked up while a change is on its way. A key is: it waits, and is planned
 * from the item as the core answered the change before it, so that two keys pressed one after the
 * other move the item twice.
 */
export function useReschedule({
  rowOf,
  announce,
}: {
  rowOf: (id: string) => ItemRow_Serialize | undefined;
  announce: (text: string) => void;
}) {
  const command = useCoreCommand();
  const client = useQueryClient();
  const readOnly = useReadOnly();
  const [pending, setPending] = useState<Pending | null>(null);
  const turn = useSendTurn();
  // The chip of the key that is being sent: drawn again on its new days, it gets the focus back
  // before the next key can be pressed.
  const keyed = useRef<string | null>(null);
  useLayoutEffect(() => {
    if (keyed.current !== null) focusChip(keyed.current);
  });

  /** Sends `change` for a pointer drop, which is not picked up while another change is on its way. */
  async function send(change: Change): Promise<Outcome> {
    if (!turn.take()) return { type: "busy" };
    return perform(change);
  }

  /** Sends `change`, which holds the turn, and gives the turn back once the answer is drawn. */
  async function perform(change: Change): Promise<Sent> {
    setPending({ id: change.id, dates: change.after });
    const switches = workspaceSwitches();
    try {
      let executed: Awaited<ReturnType<typeof command.mutateAsync>>;
      try {
        executed = await command.mutateAsync(change.command);
      } catch (failure) {
        if (switches !== workspaceSwitches()) return { type: "refused", message: SWITCHED };
        // A read-only refusal has its own toast (`execute`).
        if (failure instanceof CoreError && failure.readOnly) {
          return { type: "refused", message: null };
        }
        const message = failure instanceof Error ? failure.message : String(failure);
        toastManager.add({
          type: "error",
          title: `Could not reschedule ${change.key}`,
          description: message,
        });
        return { type: "refused", message };
      }
      if (switches === workspaceSwitches()) {
        announceDestructive(executed, {
          title: `Rescheduled ${change.key}`,
          description: `${change.title}: ${datesText(change.after)}`,
        });
      }
      // The core reports the change through `core-changed`, which reads the items again; the new
      // days are drawn until then, so the item does not jump back for a moment.
      await client.refetchQueries({
        queryKey: [CORE_QUERY_KEY],
        type: "active",
        predicate: (query) => readsItems(query.queryKey),
      });
      return { type: "done" };
    } finally {
      setPending(null);
      await turn.release();
    }
  }

  /** One key of a focused chip, when its turn has come: the same command as a drop, announced in the live region. */
  async function moveByKey({ command, id, name }: ChipPress): Promise<KeyEnd> {
    const row = rowOf(id);
    if (!row) {
      announce(`${name} was not moved: it is no longer on the calendar.`);
      return { type: "stays" };
    }
    if (readOnly) {
      announce(`${name} stays where it is: the workspace is read-only.`);
      return { type: "stays" };
    }
    const asked = keyGesture(row, command);
    if ("stays" in asked) {
      announce(`${name} stays where it is: ${asked.stays}.`);
      return { type: "stays" };
    }
    const change = changeOf(row, asked.gesture);
    if (!change) {
      announce(`${name} stays where it is.`);
      return { type: "stays" };
    }
    restoreChipFocus(id);
    // Nothing has been awaited since the turn was free, so it is ours.
    turn.take();
    keyed.current = id;
    let outcome: Sent;
    try {
      outcome = await perform(change);
    } finally {
      keyed.current = null;
    }
    const said =
      outcome.type === "done"
        ? `${name} moved to ${datesText(change.after)}.`
        : `${name} was not moved. ${outcome.message ?? "The workspace is read-only."}`;
    announce(said);
    restoreChipFocus(id);
    return outcome.type === "done" ? { type: "sent" } : { type: "refused", said };
  }

  const press = useKeyQueue<ChipPress>({ turn, announce, run: moveByKey });

  /** The keys of a focused chip: taken in the order they are pressed, each planned from the core's answer to the one before. */
  function byKey(command: ChipCommand, id: string) {
    const row = rowOf(id);
    if (row) press({ command, id, name: row.node.title });
  }

  return { pending, send, byKey };
}

/** How many frames the focus is waited for after a change: a second or so. */
const RESTORE_FRAMES = 60;

/**
 * Puts the focus back on the chip of item `id` once it is drawn again, if it has been lost: a chip
 * that moves to other days, or comes back after a refusal, is a new element.
 */
export function restoreChipFocus(id: string) {
  let frames = 0;
  const attempt = () => {
    if (!focusChip(id) && (frames += 1) < RESTORE_FRAMES) requestAnimationFrame(attempt);
  };
  requestAnimationFrame(attempt);
}

/** Puts the focus on the chip of item `id` when it has been lost; `false` when it has, and the chip is not drawn. */
function focusChip(id: string): boolean {
  const active = document.activeElement;
  if (active && active !== document.body) return true;
  const chip = document.querySelector<HTMLElement>(
    `[data-slot=calendar-chip][data-item-id="${CSS.escape(id)}"]`,
  );
  chip?.focus();
  return chip !== null;
}
