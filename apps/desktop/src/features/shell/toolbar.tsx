import type { ComponentProps, ReactNode } from "react";
import { cn } from "@/lib/utils";

/**
 * The bar under the header bar of a view with controls (docs/design.md section 6.1), 40 px high
 * with a hairline below. `start` is the view switch and the count; on the right come `controls`
 * (the filter, sort and group slots) and then `end` (the view's actions, the primary one last).
 * The bar does not wrap: what does not fit is the caller's to shorten.
 */
export function Toolbar({
  start,
  controls,
  end,
  className,
  ...props
}: Omit<ComponentProps<"div">, "children"> & {
  start: ReactNode;
  controls?: ReactNode;
  end?: ReactNode;
}) {
  return (
    <div
      className={cn("flex h-10 shrink-0 items-center gap-2 border-b px-3", className)}
      data-slot="toolbar"
      role="group"
      {...props}
    >
      <div className="flex min-w-0 items-center gap-3" data-slot="toolbar-start">
        {start}
      </div>
      <div className="ms-auto flex shrink-0 items-center gap-2" data-slot="toolbar-end">
        {controls}
        {end}
      </div>
    </div>
  );
}
