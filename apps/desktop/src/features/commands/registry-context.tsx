import { createContext, type ReactNode, useContext, useEffect, useSyncExternalStore } from "react";
import type { Action, ActionRegistry } from "./registry";

const RegistryContext = createContext<ActionRegistry | null>(null);

/** Makes `registry` the one the features below it register their actions into. */
export function ActionRegistryProvider({
  registry,
  children,
}: {
  registry: ActionRegistry;
  children: ReactNode;
}) {
  return <RegistryContext.Provider value={registry}>{children}</RegistryContext.Provider>;
}

function useActionRegistry(): ActionRegistry {
  const registry = useContext(RegistryContext);
  if (!registry) throw new Error("useActionRegistry must be used within an ActionRegistryProvider.");
  return registry;
}

/**
 * Registers `actions` for as long as the caller is mounted, and again when the array changes, so
 * a caller keeps it in `useMemo`. An ID that another action holds throws.
 */
export function useRegisterActions(actions: readonly Action[]): void {
  const registry = useActionRegistry();
  useEffect(() => registry.register(actions), [registry, actions]);
}

/** The registered actions, as of now and after every change to them. */
export function useRegisteredActions(): readonly Action[] {
  const registry = useActionRegistry();
  return useSyncExternalStore(registry.subscribe, registry.list);
}
