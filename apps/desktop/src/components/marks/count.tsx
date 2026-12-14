import type * as React from "react";
import { cn } from "@/lib/utils";

/** A number directly after the name it counts: small, muted, tabular. */
export function Count({ className, ...props }: React.ComponentProps<"span">) {
  return (
    <span
      className={cn("text-muted-foreground text-xs tabular-nums", className)}
      data-slot="count"
      {...props}
    />
  );
}
