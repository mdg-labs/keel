import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useMemo, useRef, useState } from "react";
import { toastManager } from "@/components/ui/toast";
import { datesText } from "@/features/calendar/dnd/drop";
import { type KeyEnd, type Press, useKeyQueue, useSendTurn } from "@/features/calendar/dnd/send-turn";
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
  type DateKey,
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

/** How a send ended: the core made the change, or refused it (`message` is `null` for a read-only refusal, which has its toast). */
type Sent = { type: "done" } | { type: "refused"; message: string | null };

/** How the send of a pointer edit ended: it was sent, or another edit was on its way. */
type Outcome = Sent | { type: "busy" };

/** A key of a row, waiting for its turn. */
type RowPress = Press & { key: DateKey };

/** The reads the chart is drawn from: the items, and the children of each parent, which give their order. */
function readsItems(key: readonly unknown[]): boolean {
  const type = (key[1] as Query_Deserialize | undefined)?.type;
  return type === "items" || type === "list_children";
}

const SWITCHED = "The workspace was switched before the change was sent.";

/** What `send` takes to change an item's dates: the pending edit, the command, its toast and its failure title. */
function reschedulingOf(change: DateChange) {
  const pending: Pending = { type: "dates", id: change.id, ...change.after };
  return {
    pending,
    command: change.command,
    done: { title: `Rescheduled ${change.key}`, description: `${change.title}: ${datesText(change.after)}` },
    failed: `Could not reschedule ${change.key}`,
  };
}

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
 *
 * A pointer edit is not picked up while another edit is on its way. A key is: it waits, and is
 * planned from the item as the core answered the edit before it, so that two keys pressed one
 * after the other move the bar twice.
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
  const turn = useSendTurn();

  /** Sends the edit of a pointer, which is not picked up while another edit is on its way. */
  async function send(
    next: Pending,
    run: Command_Deserialize,
    done: { title: string; description: string },
    failed: string,
  ): Promise<Outcome> {
    if (!turn.take()) return { type: "busy" };
    return perform(next, run, done, failed);
  }

  /** Sends an edit, which holds the turn, and gives the turn back once the answer is drawn. */
  async function perform(
    next: Pending,
    run: Command_Deserialize,
    done: { title: string; description: string },
    failed: string,
  ): Promise<Sent> {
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
      setPending(null);
      await turn.release();
    }
  }

  /** One key of a row, when its turn has come: planned from the item as the core last answered it. */
  async function moveByKey({ key, id, name }: RowPress): Promise<KeyEnd> {
    const { items: current, readOnly: locked, announce: say } = latest.current;
    const item = current.find((candidate) => candidate.id === id);
    if (!item) {
      say(`${name} was not moved: it is no longer on the chart.`);
      return { type: "stays" };
    }
    if (locked) {
      say(`${name} stays where it is: the workspace is read-only.`);
      return { type: "stays" };
    }
    const asked = keyDates(datesOf(item), key);
    if ("stays" in asked) {
      say(`${name} stays where it is: ${asked.stays}.`);
      return { type: "stays" };
    }
    const change = dateChange(item, asked.dates);
    if (!change) {
      say(`${name} stays where it is.`);
      return { type: "stays" };
    }
    // Nothing has been awaited since the turn was free, so it is ours.
    turn.take();
    const { pending: next, command: run, done, failed } = reschedulingOf(change);
    const outcome = await perform(next, run, done, failed);
    const said =
      outcome.type === "done"
        ? `${name} moved to ${datesText(change.after)}.`
        : `${name} was not moved. ${outcome.message ?? "The workspace is read-only."}`;
    say(said);
    return outcome.type === "done" ? { type: "sent" } : { type: "refused", said };
  }

  // What the chart's handlers read when the user acts: the latest of this render.
  const press = useKeyQueue<RowPress>({ turn, announce, run: moveByKey });
  const latest = useRef({ items, readOnly, projectId, send, announce, press });
  useEffect(() => {
    latest.current = { items, readOnly, projectId, send, announce, press };
  });

  const edits = useMemo<GanttEdits>(() => {
    const now = () => latest.current;
    // A key that waits for its turn holds the chart's pointer edits off as well: its edit is sent as
    // soon as the edit before it is answered, with no moment in between that a pointer could use.
    const allowed = () => !now().readOnly && !turn.busy();

    /** Sends a change of dates; the pending edit that shows it meanwhile is returned with it. */
    function reschedule(change: DateChange): Pending {
      const { pending, command: run, done, failed } = reschedulingOf(change);
      void now().send(pending, run, done, failed);
      return pending;
    }

    return {
      allowed,
      dates(id, drag) {
        const { items: current } = now();
        const item = current.find((candidate) => candidate.id === id);
        if (!item || !allowed()) return null;
        const change = dateChange(item, draggedDates(datesOf(item), drag));
        if (!change) return null;
        return shownWith(current, reschedule(change));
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
        const { items: current, press: enqueue } = now();
        const item = current.find((candidate) => candidate.id === id);
        if (item) enqueue({ key, id, name: item.title });
      },
    };
  }, []);

  const shown = useMemo(() => shownWith(items, pending), [items, pending]);
  return { shown, edits, readOnly };
}
