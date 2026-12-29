import { useCallback, useEffect, useMemo, useRef } from "react";

/**
 * The turn to send a change of an item's dates: one change is on its way at a time, from the
 * moment it is sent until the views have drawn what the core answered. A pointer edit that finds
 * the turn taken is not picked up; a key waits for it (`useKeyQueue`).
 */
export type SendTurn = {
  /** Whether a change holds the turn. */
  busy: () => boolean;
  /** Takes the turn; `false` when a change holds it. */
  take: () => boolean;
  /** Gives the turn back once the next commit has drawn the answer to the change that held it. */
  release: () => Promise<void>;
  /** Resolves once no change holds the turn. */
  idle: () => Promise<void>;
};

/**
 * The turn of the component that calls it. `release` waits for the commit that follows it, so that
 * whoever takes the turn next reads the items as the core answered the change before: the
 * components keep what the views were last given in the effects of that commit.
 */
export function useSendTurn(): SendTurn {
  const held = useRef(false);
  const idling = useRef<(() => void)[]>([]);
  const drawing = useRef<(() => void)[]>([]);
  useEffect(() => {
    for (const resolve of drawing.current.splice(0)) resolve();
  });
  // Nothing is drawn any more once the component is gone: whoever waits goes on.
  const gone = useRef(false);
  useEffect(() => {
    gone.current = false;
    return () => {
      gone.current = true;
      for (const resolve of drawing.current.splice(0)) resolve();
    };
  }, []);
  return useMemo(
    () => ({
      busy: () => held.current,
      take() {
        if (held.current) return false;
        held.current = true;
        return true;
      },
      async release() {
        if (!gone.current) await new Promise<void>((resolve) => drawing.current.push(resolve));
        held.current = false;
        for (const resolve of idling.current.splice(0)) resolve();
      },
      async idle() {
        while (held.current) await new Promise<void>((resolve) => idling.current.push(resolve));
      },
    }),
    [],
  );
}

/** A key pressed on an item: `name` is what the live region calls it. */
export type Press = { id: string; name: string };

/**
 * How a key ended: its change was sent and made, the core refused it (`said` is what `run`
 * announced of that), the items could not be read after the core made it, or before the next key
 * (`unconfirmed`: `said` is what `run` announced), or nothing was sent (`stays`: the item cannot
 * move that way, or the workspace is read-only), which `run` announced.
 */
export type KeyEnd =
  | { type: "sent" }
  | { type: "stays" }
  | { type: "refused"; said: string }
  | { type: "unconfirmed"; said: string };

/**
 * The keys that move an item, pressed one after another without waiting for the answer to the
 * one before: each is taken in the order it was pressed, and `run` plans it, when its turn comes,
 * from the items as the core answered the key before it. A key that comes while a pointer edit is
 * on its way waits for that answer the same way. When the core refuses a key, the keys behind it
 * for the same item are not sent, since they were meant to follow a move that did not happen, and
 * the announcement of the refusal says so. The same holds when the items could not be read after a
 * key: the keys behind it would be planned from dates the core has since changed. Keys still
 * waiting when the component goes are dropped.
 */
export function useKeyQueue<P extends Press>({
  turn,
  announce,
  run,
}: {
  turn: SendTurn;
  announce: (text: string) => void;
  /** Sends the change of `press` from the items as they are now, and says what it did. */
  run: (press: P) => Promise<KeyEnd>;
}): (press: P) => void {
  const latest = useRef({ announce, run });
  useEffect(() => {
    latest.current = { announce, run };
  });
  const waiting = useRef<P[]>([]);
  const draining = useRef(false);
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      waiting.current = [];
    };
  }, []);

  const drain = useCallback(async () => {
    if (draining.current) return;
    draining.current = true;
    try {
      for (let next = waiting.current.shift(); next; next = waiting.current.shift()) {
        await turn.idle();
        if (!alive.current) return;
        const ended = await latest.current.run(next);
        if (ended.type === "sent" || ended.type === "stays") continue;
        const skipped = waiting.current.filter((press) => press.id === next.id).length;
        if (skipped === 0) continue;
        waiting.current = waiting.current.filter((press) => press.id !== next.id);
        // One announcement: a later one in the same moment would replace the core's message.
        const rest = skipped === 1 ? "The key pressed after it was" : `The ${skipped} keys pressed after it were`;
        latest.current.announce(`${ended.said.replace(/[.\s]+$/, "")}. ${rest} not sent.`);
      }
    } finally {
      draining.current = false;
    }
  }, [turn]);

  return useCallback(
    (press: P) => {
      waiting.current.push(press);
      void drain();
    },
    [drain],
  );
}
