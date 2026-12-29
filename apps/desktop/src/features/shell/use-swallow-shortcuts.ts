import { useEffect } from "react";

/**
 * Lets no Ctrl or Meta shortcut through while `active`, for a dialog over which nothing that takes
 * input may open: the palette (Ctrl K) and the sidebar of a narrow window (Ctrl B) open over a
 * modal dialog.
 */
export function useSwallowShortcuts(active: boolean): void {
  useEffect(() => {
    if (!active) return;
    const swallow = (event: KeyboardEvent) => {
      if (!event.ctrlKey && !event.metaKey) return;
      event.preventDefault();
      event.stopPropagation();
    };
    // On the window in the capture phase, ahead of every other listener.
    window.addEventListener("keydown", swallow, true);
    return () => window.removeEventListener("keydown", swallow, true);
  }, [active]);
}
