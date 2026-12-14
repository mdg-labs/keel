import type * as React from "react";
import { cn } from "@/lib/utils";

/** The padding of a page that is read, not scanned: 32 px (docs/design.md section 4) in a column. */
export function ReadingPage({ className, ...props }: React.ComponentProps<"div">) {
  return (
    <div
      className={cn("flex flex-1 flex-col gap-4 p-8", className)}
      data-slot="reading-page"
      {...props}
    />
  );
}
