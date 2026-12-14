import type { ComponentProps, ReactNode } from "react";
import { cn } from "@/lib/utils";

/** The line every row of an item is: a grid with 8 px between its zones and 12 px at the edges. */
export const LINE = "grid items-center gap-x-2 px-3";

/** The display of one zone of a row. */
export const ZONE = "flex min-w-0 items-center";

/** The inset 2 px brand ring a row shows while the keyboard focus is in it (the guide's "keyboard focus"). */
export const ROW_FOCUS =
  "has-[[data-row-focus]:focus-visible]:ring-2 has-[[data-row-focus]:focus-visible]:ring-ring has-[[data-row-focus]:focus-visible]:ring-inset focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset";

/**
 * The row of docs/design.md section 6.3, the one surface an item has in the list, in search
 * results and in the trash: 32 px high unless the caller says otherwise, a hairline below, `--accent`
 * on hover, `--brand-subtle` while `selected` (its panel is open) and an inset brand ring for keyboard
 * focus. `template` is the grid-template classes of the zones (the caller's, so each place lists
 * what it has); a zone is a child with the `ZONE` display. An element inside the row that takes
 * keyboard focus carries `data-row-focus`, and the row shows the ring for it.
 */
export function ItemRow({
  template,
  selected = false,
  className,
  ...props
}: ComponentProps<"div"> & { template: string; selected?: boolean }) {
  return (
    <div
      aria-selected={selected || undefined}
      className={cn(
        LINE,
        template,
        "h-8 border-b text-ui outline-none",
        ROW_FOCUS,
        "hover:bg-accent",
        selected && "bg-brand-subtle hover:bg-brand-subtle",
        className,
      )}
      data-selected={selected || undefined}
      data-slot="item-row"
      role="row"
      {...props}
    />
  );
}

/** A row's shape while its content loads: the same line, height and hairline, with `children` as the zones' skeletons. */
export function SkeletonRow({ template, children }: { template: string; children: ReactNode }) {
  return (
    <div aria-hidden className={cn(LINE, template, "h-8 border-b")} data-slot="skeleton-row">
      {children}
    </div>
  );
}
