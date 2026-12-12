import { type QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { useCoreEvents } from "./core-events";

function CoreEvents({ children }: { children: ReactNode }) {
  useCoreEvents();
  return children;
}

/**
 * Gives the tree its cache of core queries and keeps it in step with the core: `core-changed`
 * invalidates what a change affects. Everything that reads through `useCoreQuery` mounts below it.
 */
export function CoreProvider({ client, children }: { client: QueryClient; children: ReactNode }) {
  return (
    <QueryClientProvider client={client}>
      <CoreEvents>{children}</CoreEvents>
    </QueryClientProvider>
  );
}
