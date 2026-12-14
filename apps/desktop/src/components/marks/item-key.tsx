import type * as React from "react";
import { cn } from "@/lib/utils";
import { META_TEXT } from "./meta-text";

/** An item's key (`KEEL-12`): mono, Meta size, muted, never wraps. */
export function ItemKey({ className, ...props }: React.ComponentProps<"span">) {
  return (
    <span
      className={cn(
        "shrink-0 whitespace-nowrap font-mono text-muted-foreground",
        META_TEXT,
        className,
      )}
      data-slot="item-key"
      {...props}
    />
  );
}
