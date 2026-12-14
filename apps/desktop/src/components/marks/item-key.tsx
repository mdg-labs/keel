import type * as React from "react";
import { cn } from "@/lib/utils";

/** An item's key (`KEEL-12`): mono, Meta size, muted, never wraps. */
export function ItemKey({ className, ...props }: React.ComponentProps<"span">) {
  return (
    <span
      className={cn(
        "shrink-0 whitespace-nowrap font-mono text-meta text-muted-foreground",
        className,
      )}
      data-slot="item-key"
      {...props}
    />
  );
}
