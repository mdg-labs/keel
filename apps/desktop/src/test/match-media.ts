import { vi } from "vitest";

const DARK_SCHEME_QUERY = "(prefers-color-scheme: dark)";

/**
 * Replaces `matchMedia` with a fake whose `prefers-color-scheme: dark` result the test controls
 * and can change while the page is mounted; every other query does not match.
 */
export function installMatchMedia(prefersDark: boolean) {
  let dark = prefersDark;
  const listeners = new Set<() => void>();

  vi.stubGlobal(
    "matchMedia",
    (query: string): MediaQueryList =>
      ({
        media: query,
        matches: query === DARK_SCHEME_QUERY ? dark : false,
        onchange: null,
        addEventListener: (_type: string, listener: () => void) => listeners.add(listener),
        removeEventListener: (_type: string, listener: () => void) =>
          listeners.delete(listener),
        addListener: (listener: () => void) => listeners.add(listener),
        removeListener: (listener: () => void) => listeners.delete(listener),
        dispatchEvent: () => true,
      }) as unknown as MediaQueryList,
  );

  return {
    setPrefersDark(next: boolean) {
      dark = next;
      for (const listener of [...listeners]) listener();
    },
  };
}
