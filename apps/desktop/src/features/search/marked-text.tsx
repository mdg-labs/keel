import { Fragment, type ReactNode } from "react";
import type { TextRange } from "@/lib/bindings.gen";
import { cn } from "@/lib/utils";

/**
 * `text` with the stretches the core says a search matched marked: `--brand-subtle` behind them,
 * and the text colour unchanged. On a selected row, whose own background is `--brand-subtle`, the
 * mark is underlined in the brand ring colour as well, so that it still shows.
 *
 * `ranges` are the core's (`SearchMatch`): in order, apart from each other, and in UTF-16 code
 * units of `text`, which is what `String.prototype.slice` takes. The page marks nothing of its own,
 * so a mark is where the index matched (accents folded, `foo-bar` as two words). A range that
 * does not fit `text` is not marked.
 */
export function MarkedText({
  text,
  ranges,
  selected = false,
}: {
  text: string;
  ranges: readonly TextRange[];
  selected?: boolean;
}) {
  const parts: ReactNode[] = [];
  let at = 0;
  for (const { start, end } of ranges) {
    if (start < at || end <= start || end > text.length) continue;
    if (start > at) parts.push(<Fragment key={`t${at}`}>{text.slice(at, start)}</Fragment>);
    parts.push(
      <mark
        className={cn(
          "rounded-xs bg-brand-subtle text-foreground",
          selected && "underline decoration-brand-ring underline-offset-2",
        )}
        key={`m${start}`}
      >
        {text.slice(start, end)}
      </mark>,
    );
    at = end;
  }
  if (at < text.length) parts.push(<Fragment key={`t${at}`}>{text.slice(at)}</Fragment>);
  return <>{parts}</>;
}
