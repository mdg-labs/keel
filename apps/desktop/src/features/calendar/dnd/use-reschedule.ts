import { useQueryClient } from "@tanstack/react-query";
import { useRef, useState } from "react";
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

/**
 * How a send ended: the core made the change, the core refused it with `message` (none for a
 * read-only refusal, which has its toast), or another change was still on its way and nothing was
 * sent.
 */
export type Outcome =
  | { type: "done" }
  | { type: "refused"; message: string | null }
  | { type: "busy" };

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
  const busy = useRef(false);

  async function send(change: Change): Promise<Outcome> {
    if (busy.current) return { type: "busy" };
    busy.current = true;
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
      busy.current = false;
      setPending(null);
    }
  }

  /** The keys of a focused chip: the same command as a drop, announced in the live region. */
  async function byKey(command: ChipCommand, id: string) {
    const row = rowOf(id);
    if (!row) return;
    const name = row.node.title;
    if (readOnly) {
      announce(`${name} stays where it is: the workspace is read-only.`);
      return;
    }
    const asked = keyGesture(row, command);
    if ("stays" in asked) {
      announce(`${name} stays where it is: ${asked.stays}.`);
      return;
    }
    const change = changeOf(row, asked.gesture);
    if (!change) return;
    restoreChipFocus(id);
    const outcome = await send(change);
    if (outcome.type === "busy") return;
    announce(
      outcome.type === "done"
        ? `${name} moved to ${datesText(change.after)}.`
        : `${name} was not moved. ${outcome.message ?? "The workspace is read-only."}`,
    );
    restoreChipFocus(id);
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
    const active = document.activeElement;
    if (active && active !== document.body) return;
    const chip = document.querySelector<HTMLElement>(
      `[data-slot=calendar-chip][data-item-id="${CSS.escape(id)}"]`,
    );
    if (chip) chip.focus();
    else if ((frames += 1) < RESTORE_FRAMES) requestAnimationFrame(attempt);
  };
  requestAnimationFrame(attempt);
}
