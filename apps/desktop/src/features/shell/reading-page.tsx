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

/**
 * A reading page whose content is a centred column of at most 720 px (docs/design.md section 4),
 * for a page beside other chrome, such as the settings next to their navigation. `className` and
 * the other props go to the column.
 */
export function ReadingColumn({ className, ...props }: React.ComponentProps<"div">) {
  return (
    <ReadingPage className="min-w-0">
      <div
        className={cn("mx-auto flex w-full max-w-180 flex-1 flex-col gap-4", className)}
        data-slot="reading-column"
        {...props}
      />
    </ReadingPage>
  );
}
