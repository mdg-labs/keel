import { useQuery } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { ItemKey, KindIcon } from "@/components/marks";
import { clipSearchText } from "@/features/search/search-params";
import { useSearchPages } from "@/features/search/use-search";
import { Skeleton } from "@/components/ui/skeleton";
import { Delayed, ErrorState } from "@/features/shell/states";
import type {
  ItemDetail_Serialize,
  ItemRow_Serialize,
  Node_Serialize,
  Query_Deserialize,
} from "@/lib/bindings.gen";
import { ask, type CoreError } from "@/lib/core";
import { coreQueryKey } from "@/lib/query-client";
import { cn } from "@/lib/utils";

/** How long the text rests before it is searched for. */
export const PALETTE_SEARCH_DEBOUNCE_MS = 300;

/** The most matches of a text search the palette lists. */
export const PALETTE_RESULT_LIMIT = 8;

/** Text that names an item by its key (`ABC-12`); whether such an item exists is the core's to say. */
const KEY_PATTERN = /^[A-Za-z][A-Za-z0-9]*-[0-9]+$/;

/** The key `text` names, in the case the core stores keys in, or `null` when it is not a key. */
export function itemKeyOf(text: string): string | null {
  return KEY_PATTERN.test(text) ? text.toUpperCase() : null;
}

/** An item the palette offers to open. */
export type PaletteItem = {
  id: string;
  key: string;
  title: string;
  kind: Exclude<Node_Serialize["kind"], "project">;
  /** The earlier key the text named, when the item has been renumbered since. */
  askedKey?: string;
};

function paletteItem(node: Node_Serialize, askedKey?: string): PaletteItem | null {
  if (node.kind === "project") return null;
  const item: PaletteItem = { id: node.id, key: node.key, title: node.title, kind: node.kind };
  if (askedKey !== undefined && askedKey !== node.key) item.askedKey = askedKey;
  return item;
}

/** What the palette knows of the items for the text typed. */
export type ItemResults =
  /** Nothing is typed, so nothing is asked. */
  | { state: "idle" }
  | { state: "loading" }
  | { state: "error"; error: CoreError; retry: () => void }
  | { state: "ready"; items: PaletteItem[] };

/** `value`, once it has stayed the same for `ms`; the first value at once. */
function useRested(value: string, ms: number): string {
  const [rested, setRested] = useState(value);
  useEffect(() => {
    if (value === rested) return;
    const timer = window.setTimeout(() => setRested(value), ms);
    return () => window.clearTimeout(timer);
  }, [value, rested, ms]);
  return rested;
}

/**
 * The items that `text` finds. A text that is a key is resolved at once through `item_by_key`,
 * which also finds an item by a key it had before (the core follows the alias); any other text is
 * searched for once the typing has rested, and the matches of an earlier text are never shown for
 * a later one.
 */
export function useItemResults(text: string): ItemResults {
  const typed = clipSearchText(text.trim());
  const key = itemKeyOf(typed);
  const rested = useRested(typed, PALETTE_SEARCH_DEBOUNCE_MS);

  const question: Query_Deserialize = { type: "item_by_key", key: key ?? "" };
  const byKey = useQuery<ItemDetail_Serialize | null, CoreError>({
    queryKey: coreQueryKey(question),
    queryFn: () => ask(question, "item"),
    enabled: key !== null,
  });
  const search = useSearchPages(rested, undefined, key === null && typed !== "" && rested === typed, PALETTE_RESULT_LIMIT);

  if (typed === "") return { state: "idle" };
  if (key !== null) {
    // A lookup that failed again keeps the answer before it, which may be "no such item": that
    // is not shown as the answer when the core could not be asked.
    if (!byKey.data && byKey.isError) {
      return { state: "error", error: byKey.error, retry: () => void byKey.refetch() };
    }
    if (byKey.data === undefined) return { state: "loading" };
    const found = byKey.data === null ? null : paletteItem(byKey.data.node, key);
    return { state: "ready", items: found ? [found] : [] };
  }
  if (rested !== typed) return { state: "loading" };
  const items = search.rows
    .slice(0, PALETTE_RESULT_LIMIT)
    .flatMap((row: ItemRow_Serialize) => paletteItem(row.node) ?? []);
  if (items.length === 0 && search.isError) {
    return { state: "error", error: search.error, retry: () => void search.refetch() };
  }
  if (search.data === undefined) return { state: "loading" };
  return { state: "ready", items };
}

/** An item as a row of the palette: its kind, key and title, and the key it was asked for by when that was an old one. */
export function ItemLine({ item }: { item: PaletteItem }) {
  return (
    <span className="flex min-w-0 flex-1 items-center gap-2">
      <KindIcon kind={item.kind} />
      <ItemKey>{item.key}</ItemKey>
      <span className="truncate text-ui">{item.title}</span>
      {item.askedKey ? (
        <span className="ms-auto shrink-0 text-meta text-muted-foreground">was {item.askedKey}</span>
      ) : null}
    </span>
  );
}

/** The title widths of the skeleton's rows: one row each. */
const SKELETON_TITLES = ["w-2/5", "w-3/5", "w-1/3"];

/** The shape of the item rows that are coming: kind icon, key and title (docs/design.md section 6.10). */
function ItemsSkeleton() {
  return (
    <div aria-label="Searching items" className="flex flex-col px-2 pt-2" role="status">
      {SKELETON_TITLES.map((title) => (
        <div aria-hidden className="flex h-8 items-center gap-2 px-2" key={title}>
          <Skeleton className="size-3.5 shrink-0" />
          <Skeleton className="h-3 w-14 shrink-0" />
          <Skeleton className={cn("h-3.5", title)} />
        </div>
      ))}
    </div>
  );
}

/** What stands above the list while the items load, and in place of them when they could not be loaded. */
export function ItemsStatus({ results }: { results: ItemResults }) {
  if (results.state === "loading") {
    return (
      <Delayed>
        <ItemsSkeleton />
      </Delayed>
    );
  }
  if (results.state === "error") {
    return (
      <div className="px-4">
        <ErrorState
          error={results.error}
          onRetry={results.retry}
          title="The items could not be searched"
        />
      </div>
    );
  }
  return null;
}
