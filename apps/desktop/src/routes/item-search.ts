/** The search parameter every route has: the item whose detail panel is open. */
export type ItemSearch = { item?: string };

/**
 * Reads the `item` parameter of the URL; a value that is not a non-empty string is dropped. The
 * key is always present, with `undefined`, because the router merges what this returns over the
 * raw parameters and would otherwise keep the unknown value.
 */
export function parseItemSearch(search: Record<string, unknown>): ItemSearch {
  return {
    item: typeof search.item === "string" && search.item !== "" ? search.item : undefined,
  };
}
