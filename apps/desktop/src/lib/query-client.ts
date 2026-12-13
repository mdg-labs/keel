import { QueryClient } from "@tanstack/react-query";
import type { Query_Deserialize } from "./bindings.gen";

/** The first element of every query key of a core query; `core-events.ts` invalidates by it. */
export const CORE_QUERY_KEY = "core";

/** The key of a core query: derived from the `Query` value, so equal queries share one entry. */
export function coreQueryKey(query: Query_Deserialize) {
  return [CORE_QUERY_KEY, query] as const;
}

/**
 * A client for core queries. The core is local and tells every change through `core-changed`
 * (`core-events.ts`), so a cached answer stays current until an event invalidates it; nothing
 * refetches on its own. A failed request is not retried: the errors of the core are answers.
 *
 * Every request goes to the local core over Tauri IPC and never to the network, so none waits for
 * the network: the default network mode would pause them while the system reports being offline.
 */
export function createQueryClient() {
  return new QueryClient({
    defaultOptions: {
      queries: {
        staleTime: Infinity,
        retry: false,
        refetchOnWindowFocus: false,
        networkMode: "always",
      },
      mutations: { retry: false, networkMode: "always" },
    },
  });
}

export const queryClient = createQueryClient();
