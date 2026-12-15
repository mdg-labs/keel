import { installMockCore } from "@/test/mock-core";

type Invoke = (command: string, args?: unknown, options?: unknown) => Promise<unknown>;
type Internals = { __TAURI_INTERNALS__: { invoke: Invoke } };

type Lookup = { type: string; key?: string };

/**
 * The mock core with `item_by_key` added, which the shared mock does not answer: it finds an item
 * of `state.items` by its key, in any case, the one whose current key it is before one that holds
 * it as an alias, and answers it as `get_item` does. A lookup is recorded in `calls` like the
 * mock's own. `failNext` makes the next lookup fail once.
 */
export function installPaletteCore() {
  const shell = installMockCore();
  const internals = (window as unknown as Internals).__TAURI_INTERNALS__;
  const inner = internals.invoke;
  const faults = { failNext: null as (() => never) | null };

  internals.invoke = async (command, args, options) => {
    const query = command === "core_query" ? (args as { query: Lookup }).query : null;
    if (query?.type !== "item_by_key") return inner(command, args, options);
    shell.calls.push({ command, payload: args });
    if (faults.failNext) {
      const fail = faults.failNext;
      faults.failNext = null;
      fail();
    }
    const wanted = (query.key ?? "").toUpperCase();
    const held = shell.state.items
      .filter((item) => !item.tombstone)
      .flatMap((item) => {
        const rank = item.key === wanted ? 0 : item.key_aliases.includes(wanted) ? 1 : null;
        return rank === null ? [] : [{ rank, item }];
      })
      .sort(
        (a, b) =>
          a.rank - b.rank ||
          a.item.audit.created_at - b.item.audit.created_at ||
          (a.item.id < b.item.id ? -1 : 1),
      );
    const first = held[0];
    if (!first) return { type: "item", value: null };
    return inner(
      "core_query",
      { query: { type: "get_item", id: first.item.id, include_deleted: false } },
      options,
    );
  };

  return { ...shell, faults };
}
