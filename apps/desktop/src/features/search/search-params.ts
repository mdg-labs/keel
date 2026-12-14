/**
 * The most characters in the text of a search, counted as the core counts them: Unicode scalar
 * values, not UTF-16 units. Mirrors `MAX_SEARCH_TEXT_CHARS` in `crates/keel-domain/src/filter.rs`;
 * the bindings do not export it.
 */
export const MAX_SEARCH_TEXT_CHARS = 256;

/** `text` cut to `MAX_SEARCH_TEXT_CHARS` characters, never in the middle of a character. */
export function clipSearchText(text: string): string {
  let count = 0;
  for (let at = 0; at < text.length; ) {
    if (count === MAX_SEARCH_TEXT_CHARS) return text.slice(0, at);
    at += (text.codePointAt(at) ?? 0) > 0xffff ? 2 : 1;
    count += 1;
  }
  return text;
}

/** The search parameters of the search route: the text, the project it is limited to, the open item. */
export type SearchParams = { q?: string; project?: string; item?: string };

const nonEmpty = (value: unknown) => (typeof value === "string" && value !== "" ? value : undefined);

/**
 * Reads the search parameters of the URL. The text is cut to the limit the core enforces, so that
 * an address typed by hand never makes a search the core refuses for its length. The keys are
 * always present, with `undefined`, because the router merges what this returns over the raw
 * parameters and would otherwise keep the unknown value.
 */
export function parseSearchParams(search: Record<string, unknown>): SearchParams {
  const q = nonEmpty(search.q);
  return {
    q: q === undefined ? undefined : clipSearchText(q),
    project: nonEmpty(search.project),
    item: nonEmpty(search.item),
  };
}
