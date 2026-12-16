import { useSyncExternalStore } from "react";

/** How often the shared clock ticks; a relative time reads in whole minutes, so it is never older than this. */
export const NOW_TICK_MS = 30_000;

const listeners = new Set<() => void>();
let current = Date.now();
let timer: ReturnType<typeof setInterval> | undefined;

function subscribe(listener: () => void): () => void {
  if (listeners.size === 0) {
    current = Date.now();
    timer = setInterval(() => {
      current = Date.now();
      for (const notify of listeners) notify();
    }, NOW_TICK_MS);
  }
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
    if (listeners.size === 0) {
      clearInterval(timer);
      timer = undefined;
    }
  };
}

/**
 * The current time, refreshed every `NOW_TICK_MS` while a component that reads it is mounted. One
 * timer serves every reader and runs only while there is one, so a closed panel keeps none.
 */
export function useNow(): number {
  return useSyncExternalStore(subscribe, () => current);
}
