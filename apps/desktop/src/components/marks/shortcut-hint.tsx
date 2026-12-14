import type * as React from "react";
import { Kbd } from "@/components/ui/kbd";
import { cn } from "@/lib/utils";

/** A keyboard shortcut shown where its action is: the coss `Kbd`, muted, in Meta size. */
export function ShortcutHint({ className, ...props }: React.ComponentProps<"kbd">) {
  return <Kbd className={cn("text-meta", className)} data-slot="shortcut-hint" {...props} />;
}
