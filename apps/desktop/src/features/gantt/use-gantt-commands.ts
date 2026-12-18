import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useMemo, useRef, useState } from "react";
import { toastManager } from "@/components/ui/toast";
import { datesText } from "@/features/calendar/dnd/drop";
import { announceDestructive } from "@/features/undo/announce";
import type { Command_Deserialize, NodeId, Query_Deserialize } from "@/lib/bindings.gen";
import { CoreError, workspaceSwitches } from "@/lib/core";
import { CORE_QUERY_KEY } from "@/lib/query-client";
import { useReadOnly } from "@/lib/read-only";
import { useCoreCommand } from "@/lib/use-core";
import type { GanttItem } from "./data";
import {
  type DateChange,
  dateChange,
  datesOf,
  draggedDates,
  type GanttEdits,
  keyDates,
  type RowDrop,
  type RowMove,
  rowMove,
  withDates,
  withMove,
} from "./edits";
import { childrenRead } from "./use-gantt-items";

/** The edit that is on its way: what the chart shows of it until the items have been read again. */
type Pending =
  | { type: "dates"; id: string; start: GanttItem["start"]; due: GanttItem["due"] }
  | { type: "move"; move: RowMove; parent: string | null };

/** How a send ended: the core made the change, refused it (`message` is `null` for a read-only refusal, which has its toast), or another edit was on its way. */
type Outcome = { type: "done" } | { type: "refused"; message: string | null } | { type: "busy" };

/** The reads the chart is drawn from: the items, and the children of each parent, which give their order. */
function readsItems(key: readonly unknown[]): boolean {
  const type = (key[1] as Query_Deserialize | undefined)?.type;
  return type === "items" || type === "list_children";
}

const SWITCHED = "The workspace was switched before the change was sent.";

function shownWith(items: readonly GanttItem[], pending: Pending | null): readonly GanttItem[] {
  if (pending === null) return items;
  if (pending.type === "dates") return withDates(items, pending.id, pending);
  return withMove(items, pending.move, pending.parent);
}

/**
 * The edits of the Gantt chart: a bar dragged or moved by a key, an end of it dragged, a row
 * dropped. Each is one core command (`UpdateItem` or `MoveItem`), so that one undo takes it back,
 * and each is sent for the item as the core last answered it. `items` are the items read from the
 * core; `shown` is those with the edit that is on its way applied, from the moment it is sent until
 * the items have been read again, or until the core refused it, so that the chart never draws the
 * old place of what was just dropped. An accepted edit gets a toast that offers Undo, a refused one
 * a toast with the core's message. A command that fails after the workspace was switched is about
 * the workspace that was left, so it says nothing over the one that is open now. `announce` tells
 * assistive technology what a key did.
 */
export function useGanttCommands({
  projectId,
  items,
  announce,
}: {
  projectId: NodeId;
  items: readonly GanttItem[];
  announce: (text: string) => void;
}): { shown: readonly GanttItem[]; edits: GanttEdits; readOnly: boolean } {
  const command = useCoreCommand();
  const client = useQueryClient();
  const readOnly = useReadOnly();
  const [pending, setPending] = useState<Pending | null>(null);
  const busy = useRef(false);

  async function send(
    next: Pending,
    run: Command_Deserialize,
    done: { title: string; description: string },
    failed: string,
  ): Promise<Outcome> {
    if (busy.current) return { type: "busy" };
    busy.current = true;
    setPending(next);
    const switches = workspaceSwitches();
    try {
      let executed: Awaited<ReturnType<typeof command.mutateAsync>>;
      try {
        executed = await command.mutateAsync(run);
      } catch (failure) {
        if (switches !== workspaceSwitches()) return { type: "refused", message: SWITCHED };
        // A read-only refusal has its own toast (`execute`).
        if (failure instanceof CoreError && failure.readOnly) return { type: "refused", message: null };
        const message = failure instanceof Error ? failure.message : String(failure);
        toastManager.add({ type: "error", title: failed, description: message });
        return { type: "refused", message };
      }
      if (switches === workspaceSwitches()) announceDestructive(executed, done);
      // The core reports the change through `core-changed`, which reads the items again; the new
      // place is drawn until then, so the item does not jump back for a moment. The order of the
      // children of the parent a row went under is read with them: the chart reads it only once
      // that parent has more than one child, which this move may be what makes it, and rows with no
      // order read yet stand in the order of their ranks.
      await Promise.all([
        client.refetchQueries({
          queryKey: [CORE_QUERY_KEY],
          type: "active",
          predicate: (query) => readsItems(query.queryKey),
        }),
        next.type === "move"
          ? client.fetchQuery({ ...childrenRead(next.move.home), staleTime: 0 }).catch(() => undefined)
          : undefined,
      ]);
      return { type: "done" };
    } finally {
      busy.current = false;
      setPending(null);
    }
  }

  // What the chart's handlers read when the user acts: the latest of this render.
  const latest = useRef({ items, readOnly, projectId, send, announce });
  useEffect(() => {
    latest.current = { items, readOnly, projectId, send, announce };
  });

  const edits = useMemo<GanttEdits>(() => {
    const now = () => latest.current;
    const allowed = () => !now().readOnly && !busy.current;

    /** Sends a change of dates; the pending edit that shows it meanwhile is returned with it. */
    function reschedule(change: DateChange): { pending: Pending; outcome: Promise<Outcome> } {
      const pending: Pending = { type: "dates", id: change.id, ...change.after };
      const outcome = now().send(
        pending,
        change.command,
        { title: `Rescheduled ${change.key}`, description: `${change.title}: ${datesText(change.after)}` },
        `Could not reschedule ${change.key}`,
      );
      return { pending, outcome };
    }

    return {
      allowed,
      dates(id, drag) {
        const { items: current } = now();
        const item = current.find((candidate) => candidate.id === id);
        if (!item || !allowed()) return null;
        const change = dateChange(item, draggedDates(datesOf(item), drag));
        if (!change) return null;
        return shownWith(current, reschedule(change).pending);
      },
      move(id, drop: RowDrop) {
        const { items: current, projectId: project } = now();
        const item = current.find((candidate) => candidate.id === id);
        if (!item || !allowed()) return null;
        const move = rowMove(current, item, drop, project);
        if (!move) return null;
        const next: Pending = { type: "move", move, parent: drop.parent };
        void now().send(
          next,
          move.command,
          { title: `Moved ${move.key}`, description: `${move.title}: ${move.where}` },
          `Could not move ${move.key}`,
        );
        return shownWith(current, next);
      },
      key(key, id) {
        const { items: current, readOnly: locked, announce: say } = now();
        const item = current.find((candidate) => candidate.id === id);
        if (!item) return;
        if (locked) {
          say(`${item.title} stays where it is: the workspace is read-only.`);
          return;
        }
        const asked = keyDates(datesOf(item), key);
        if ("stays" in asked) {
          say(`${item.title} stays where it is: ${asked.stays}.`);
          return;
        }
        const change = dateChange(item, asked.dates);
        if (!change || busy.current) return;
        void reschedule(change).outcome.then((outcome) => {
          if (outcome.type === "busy") return;
          say(
            outcome.type === "done"
              ? `${item.title} moved to ${datesText(change.after)}.`
              : `${item.title} was not moved. ${outcome.message ?? "The workspace is read-only."}`,
          );
        });
      },
    };
  }, []);

  const shown = useMemo(() => shownWith(items, pending), [items, pending]);
  return { shown, edits, readOnly };
}
