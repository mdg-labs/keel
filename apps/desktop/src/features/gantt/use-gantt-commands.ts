import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useMemo, useReducer, useRef, useState } from "react";
import { toastManager } from "@/components/ui/toast";
import { datesText } from "@/features/calendar/dnd/drop";
import { offerRetry, refetchConfirmed, useConfirmedByRead } from "@/features/calendar/dnd/refresh";
import { type KeyEnd, type Press, useKeyQueue, useSendTurn } from "@/features/calendar/dnd/send-turn";
import { announceDestructive } from "@/features/undo/announce";
import type { Command_Deserialize, LocalDate, NodeId, Query_Deserialize } from "@/lib/bindings.gen";
import { ask, CoreError, isOutcomeUnknown, workspaceSwitches } from "@/lib/core";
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
  storedMove,
  withDates,
  withMove,
} from "./edits";
import { type GanttLink, pairText } from "./links";

/** The edit that is on its way: what the chart shows of it until the items have been read again. */
type Pending =
  | { type: "dates"; id: string; start: GanttItem["start"]; due: GanttItem["due"] }
  | { type: "move"; move: RowMove; parent: string | null };

/** What an edit sends: a command, or a read that gives it, which fails the edit when it fails. */
type Run = Command_Deserialize | (() => Promise<Command_Deserialize>);

/**
 * How a send ended: the core made the change, the core made it but the chart's reads could not be
 * repeated afterwards (`unconfirmed`, with why), it cannot be told whether the core made it
 * (`unknown`, with why; `execute` has shown its toast), or the core refused it (`message` is `null`
 * for a read-only refusal, which has its toast).
 */
type Sent =
  | { type: "done" }
  | { type: "unconfirmed"; message: string }
  | { type: "unknown"; message: string }
  | { type: "refused"; message: string | null };

/** How the send of a pointer edit ended: it was sent, or another edit was on its way. */
type Outcome = Sent | { type: "busy" };

/** What waits for its turn: a key of a row, or a link that was dragged or asked to go. */
type RowPress = Press &
  (
    | { type: "key"; key: DateKey }
    | { type: "add-link"; from: string; to: string }
    | { type: "remove-link"; link: string }
  );

/** What an edit changes on the chart, and so which of the chart's reads it reads again before it lets go of the turn. */
type Refresh = "dates" | "move" | "link";

/**
 * The reads the chart is drawn from: the items, in the order of the tree, and the dependencies,
 * which give the links and whether each is violated. A change of dates changes both, a move the
 * first and a link the last.
 */
const READS: Record<Refresh, readonly string[]> = {
  dates: ["items", "list_dependencies"],
  move: ["items"],
  link: ["list_dependencies"],
};

function readsOf(refresh: Refresh): (key: readonly unknown[]) => boolean {
  return (key) => READS[refresh].includes((key[1] as Query_Deserialize | undefined)?.type ?? "");
}

/**
 * The command of a move. It names as the sibling to go after one of the stored children of the new
 * parent, read from the core (deleted ones included): a row shown under the parent because its own
 * parent is deleted is not one, and the core refuses it as the sibling.
 */
async function storedMoveOf(move: RowMove): Promise<Command_Deserialize> {
  const children = await ask({ type: "list_children", parent: move.home, include_deleted: true }, "items");
  return storedMove(
    move,
    children.rows.map((row) => row.node.id),
  );
}

/** What a press says and how it ends, from how its send ended: `text` is what it says when it was made, when the core refused it and when neither can be told. */
function endedBy(
  outcome: Sent,
  text: { done: string; refused: string; unknown: string },
): { said: string; end: KeyEnd } {
  if (outcome.type === "unconfirmed") {
    const said = `${text.done.replace(/\.$/, "")}, but the chart could not be refreshed. ${outcome.message}`;
    return { said, end: { type: "unconfirmed", said } };
  }
  if (outcome.type === "done") return { said: text.done, end: { type: "sent" } };
  const said =
    outcome.type === "unknown"
      ? `${text.unknown} ${outcome.message}`
      : `${text.refused} ${outcome.message ?? "The workspace is read-only."}`;
  return { said, end: { type: "refused", said } };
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

function shownWith(items: readonly GanttItem[], pending: Pending | null, today: LocalDate): readonly GanttItem[] {
  if (pending === null) return items;
  if (pending.type === "dates") return withDates(items, pending.id, pending, today);
  return withMove(items, pending.move, pending.parent);
}

/**
 * The edits of the Gantt chart: a bar dragged or moved by a key, an end of it dragged, a row
 * dropped, a link dragged between two bars or removed. Each is one core command (`UpdateItem`,
 * `MoveItem`, `AddDependency` or `RemoveDependency`), so that one undo takes it back,
 * and each is sent for the item as the core last answered it. `items` are the items read from the
 * core; `shown` is those with the edit that is on its way applied, from the moment it is sent until
 * the items have been read again, or until the core refused it, so that the chart never draws the
 * old place of what was just dropped. An accepted edit gets a toast that offers Undo, a refused one
 * a toast with the core's message. A command that fails after the workspace was switched is about
 * the workspace that was left, so it says nothing over the one that is open now. `announce` tells
 * assistive technology what a key did.
 *
 * A pointer edit of a bar or a row is not picked up while another edit is on its way, or while the
 * items drawn are unconfirmed (below). A key is: it waits, and is planned from the item as the core
 * answered the edit before it, so that two keys pressed one after the other move the bar twice. A
 * link is: it has no drag of the chart to hold off (the chart cannot ask), so its dependency is sent
 * when the edit before it has been drawn, and is drawn once the dependencies have been read again.
 *
 * When the reads cannot be repeated after the core made an edit, the edit stays drawn until a read
 * of the items replaces it, keeps its Undo and is never sent again; an error toast offers a retry.
 * Until the reads have been repeated, nothing is planned from the items or links drawn: a key, and
 * a link that was dragged or asked to go, repeats them first, and is announced and not sent, with
 * the presses behind it for the same row or link, when that fails as well.
 */
export function useGanttCommands({
  projectId,
  items,
  links,
  today,
  announce,
}: {
  projectId: NodeId;
  items: readonly GanttItem[];
  links: readonly GanttLink[];
  /** The local calendar day the chart counts overdue from. */
  today: LocalDate;
  announce: (text: string) => void;
}): { shown: readonly GanttItem[]; edits: GanttEdits; readOnly: boolean } {
  const command = useCoreCommand();
  const client = useQueryClient();
  const readOnly = useReadOnly();
  const [pending, setPending] = useState<Pending | null>(null);
  // A link edit shows nothing meanwhile, so nothing changes when it ends if its reads return what
  // they held: `drawn` makes the commit that the turn is given back after.
  const [, drawn] = useReducer((count: number) => count + 1, 0);
  const turn = useSendTurn();
  // Set when the chart's reads could not be repeated after an edit the core made: the items drawn
  // may be older than the core's answer, until a read of all of them succeeds.
  const unconfirmed = useRef(false);
  // Set while `pending` is kept over reads that failed: the next read of the items replaces it.
  const kept = useRef(false);
  useConfirmedByRead(readsOf("dates"), kept, unconfirmed, {
    replaced: () => {
      kept.current = false;
      setPending(null);
    },
    confirmed: () => {
      unconfirmed.current = false;
    },
  });

  /** Repeats the chart's reads under the turn; why that failed, or `null`. */
  async function confirm(): Promise<string | null> {
    while (!turn.take()) await turn.idle();
    try {
      const failure = await refetchConfirmed(client, readsOf("dates"));
      unconfirmed.current = failure !== null;
      if (failure === null) {
        kept.current = false;
        setPending(null);
      }
      return failure;
    } finally {
      drawn();
      await turn.release();
    }
  }

  /** Sends the edit of a pointer, which is not picked up while another edit is on its way. */
  async function send(
    next: Pending,
    run: Run,
    done: { title: string; description: string },
    failed: string,
  ): Promise<Outcome> {
    if (!turn.take()) return { type: "busy" };
    return perform(next, run, done, failed);
  }

  /** Sends an edit, which holds the turn, and gives the turn back once the answer is drawn. `next` is what the chart shows meanwhile: nothing for a link. */
  async function perform(
    next: Pending | null,
    run: Run,
    done: { title: string; description: string },
    failed: string,
  ): Promise<Sent> {
    kept.current = false;
    if (next !== null) setPending(next);
    const refresh: Refresh = next === null ? "link" : next.type === "dates" ? "dates" : "move";
    const switches = workspaceSwitches();
    // The edit stays drawn when its answer could not be read.
    let keep = false;
    try {
      let executed: Awaited<ReturnType<typeof command.mutateAsync>>;
      try {
        executed = await command.mutateAsync(typeof run === "function" ? await run() : run);
      } catch (failure) {
        if (switches !== workspaceSwitches()) return { type: "refused", message: SWITCHED };
        // A read-only refusal has its own toast (`execute`).
        if (failure instanceof CoreError && failure.readOnly) return { type: "refused", message: null };
        const message = failure instanceof Error ? failure.message : String(failure);
        if (isOutcomeUnknown(failure)) return { type: "unknown", message };
        toastManager.add({ type: "error", title: failed, description: message });
        return { type: "refused", message };
      }
      if (switches === workspaceSwitches()) announceDestructive(executed, done);
      // The core reports the change through `core-changed`, which reads the items again; the new
      // place is drawn until then, so the item does not jump back for a moment.
      const failure = await refetchConfirmed(client, readsOf(refresh));
      if (failure === null) {
        unconfirmed.current = false;
        return { type: "done" };
      }
      if (switches !== workspaceSwitches()) return { type: "done" };
      unconfirmed.current = true;
      keep = next !== null;
      kept.current = keep;
      offerRetry({ title: `${done.title}, but the chart could not be refreshed`, message: failure, retry: confirm });
      return { type: "unconfirmed", message: failure };
    } finally {
      if (!keep) setPending(null);
      if (next === null) drawn();
      await turn.release();
    }
  }

  /** One key of a row, when its turn has come: planned from the item as the core last answered it. */
  async function moveByKey({ key, id, name }: RowPress & { type: "key" }): Promise<KeyEnd> {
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
    const { said, end } = endedBy(outcome, {
      done: `${name} moved to ${datesText(change.after)}.`,
      refused: `${name} was not moved.`,
      unknown: `It is not known whether ${name} was moved.`,
    });
    say(said);
    return end;
  }

  /** A dependency that was dragged between two bars, when its turn has come. */
  async function addLinkOf({ from, to }: RowPress & { type: "add-link" }): Promise<KeyEnd> {
    const { items: current, readOnly: locked, announce: say } = latest.current;
    const predecessor = current.find((candidate) => candidate.id === from);
    const successor = current.find((candidate) => candidate.id === to);
    if (!predecessor || !successor) {
      say("The dependency was not added: an item is no longer on the chart.");
      return { type: "stays" };
    }
    if (locked) {
      say("The dependency was not added: the workspace is read-only.");
      return { type: "stays" };
    }
    // Nothing has been awaited since the turn was free, so it is ours.
    turn.take();
    const text = pairText({ fromKey: predecessor.key, toKey: successor.key }, "waits for");
    const outcome = await perform(
      null,
      { type: "add_dependency", from, to },
      { title: "Dependency added", description: text },
      "Could not add the dependency",
    );
    const { said, end } = endedBy(outcome, {
      done: `${text}.`,
      refused: "The dependency was not added.",
      unknown: "It is not known whether the dependency was added.",
    });
    say(said);
    return end;
  }

  /** A dependency that was asked to go, when its turn has come. */
  async function removeLinkOf({ link: id }: RowPress & { type: "remove-link" }): Promise<KeyEnd> {
    const { links: current, readOnly: locked, announce: say } = latest.current;
    const link = current.find((candidate) => candidate.id === id);
    if (!link) {
      say("The dependency was not removed: it is no longer on the chart.");
      return { type: "stays" };
    }
    if (locked) {
      say("The dependency stays: the workspace is read-only.");
      return { type: "stays" };
    }
    turn.take();
    const text = pairText(link, "no longer waits for");
    const outcome = await perform(
      null,
      { type: "remove_dependency", from: link.from, to: link.to },
      { title: "Dependency removed", description: text },
      "Could not remove the dependency",
    );
    const { said, end } = endedBy(outcome, {
      done: `${text}.`,
      refused: "The dependency was not removed.",
      unknown: "It is not known whether the dependency was removed.",
    });
    say(said);
    return end;
  }

  /**
   * What a press asks, when its turn has come. While the items drawn are unconfirmed it repeats the
   * chart's reads first, so that it is planned from the render that has them, and it is announced
   * and not sent when that fails. A read-only workspace sends nothing, so nothing is repeated there.
   */
  async function runPress(next: RowPress): Promise<KeyEnd> {
    if (unconfirmed.current && !latest.current.readOnly) {
      const failure = await confirm();
      if (failure !== null) {
        const refused =
          next.type === "key"
            ? `${next.name} was not moved`
            : `The dependency was not ${next.type === "add-link" ? "added" : "removed"}`;
        const said = `${refused}: the chart could not be refreshed after the edit before. ${failure}`;
        latest.current.announce(said);
        return { type: "unconfirmed", said };
      }
    }
    if (next.type === "key") return moveByKey(next);
    return next.type === "add-link" ? addLinkOf(next) : removeLinkOf(next);
  }

  // What the chart's handlers read when the user acts: the latest of this render.
  const press = useKeyQueue<RowPress>({ turn, announce, run: runPress });
  const latest = useRef({ items, links, readOnly, projectId, today, send, announce, press });
  useEffect(() => {
    latest.current = { items, links, readOnly, projectId, today, send, announce, press };
  });

  const edits = useMemo<GanttEdits>(() => {
    const now = () => latest.current;
    // A key that waits for its turn holds the chart's pointer edits off as well: its edit is sent as
    // soon as the edit before it is answered, with no moment in between that a pointer could use.
    // While the items drawn are unconfirmed, a drag would be planned from them, so none is either.
    const allowed = () => !now().readOnly && !turn.busy() && !unconfirmed.current;

    /** Sends a change of dates; the pending edit that shows it meanwhile is returned with it. */
    function reschedule(change: DateChange): Pending {
      const { pending, command: run, done, failed } = reschedulingOf(change);
      void now().send(pending, run, done, failed);
      return pending;
    }

    return {
      allowed,
      dates(id, drag) {
        const { items: current, today: day } = now();
        const item = current.find((candidate) => candidate.id === id);
        if (!item || !allowed()) return null;
        const change = dateChange(item, draggedDates(datesOf(item), drag));
        if (!change) return null;
        return shownWith(current, reschedule(change), day);
      },
      move(id, drop: RowDrop) {
        const { items: current, projectId: project, today: day } = now();
        const item = current.find((candidate) => candidate.id === id);
        if (!item || !allowed()) return null;
        const move = rowMove(current, item, drop, project);
        if (!move) return null;
        const next: Pending = { type: "move", move, parent: drop.parent };
        void now().send(
          next,
          () => storedMoveOf(move),
          { title: `Moved ${move.key}`, description: `${move.title}: ${move.where}` },
          `Could not move ${move.key}`,
        );
        return shownWith(current, next, day);
      },
      key(key, id) {
        const { items: current, press: enqueue } = now();
        const item = current.find((candidate) => candidate.id === id);
        if (item) enqueue({ type: "key", key, id, name: item.title });
      },
      addLink(from, to) {
        const { items: current, press: enqueue } = now();
        const successor = current.find((candidate) => candidate.id === to);
        enqueue({ type: "add-link", from, to, id: `link:${from}>${to}`, name: successor?.title ?? to });
      },
      removeLink(link) {
        now().press({ type: "remove-link", link, id: `link:${link}`, name: link });
      },
    };
  }, []);

  const shown = useMemo(() => shownWith(items, pending, today), [items, pending, today]);
  return { shown, edits, readOnly };
}
