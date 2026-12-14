import { Fragment, type ReactNode } from "react";
import { cn } from "@/lib/utils";

const escape = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/**
 * The stretches of `text` a search for `query` matches: each word of the query, at the start of a
 * word of the text and without regard to case, as the core matches (every word, by prefix).
 * Overlapping stretches are merged.
 */
export function matchedRanges(text: string, query: string): [number, number][] {
  const found: [number, number][] = [];
  for (const word of new Set(query.split(/\s+/).filter((part) => part !== ""))) {
    const pattern = new RegExp(`(?<![\\p{L}\\p{N}])${escape(word)}`, "giu");
    for (const match of text.matchAll(pattern)) {
      found.push([match.index, match.index + match[0].length]);
    }
  }
  found.sort((a, b) => a[0] - b[0] || a[1] - b[1]);
  const merged: [number, number][] = [];
  for (const range of found) {
    const last = merged.at(-1);
    if (last && range[0] <= last[1]) last[1] = Math.max(last[1], range[1]);
    else merged.push([...range]);
  }
  return merged;
}

/**
 * `text` with what a search for `query` matches marked: `--brand-subtle` behind it, and the
 * text colour unchanged. On a selected row, whose own background is `--brand-subtle`, the mark is
 * underlined in the brand ring colour as well, so that it still shows.
 */
export function MarkedText({
  text,
  query,
  selected = false,
}: {
  text: string;
  query: string;
  selected?: boolean;
}) {
  const ranges = matchedRanges(text, query);
  const parts: ReactNode[] = [];
  let at = 0;
  for (const [from, to] of ranges) {
    if (from > at) parts.push(<Fragment key={`t${at}`}>{text.slice(at, from)}</Fragment>);
    parts.push(
      <mark
        className={cn(
          "rounded-xs bg-brand-subtle text-foreground",
          selected && "underline decoration-brand-ring underline-offset-2",
        )}
        key={`m${from}`}
      >
        {text.slice(from, to)}
      </mark>,
    );
    at = to;
  }
  if (at < text.length) parts.push(<Fragment key={`t${at}`}>{text.slice(at)}</Fragment>);
  return <>{parts}</>;
}
