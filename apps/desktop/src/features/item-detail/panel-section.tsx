import { PlusIcon } from "lucide-react";
import type { ComponentProps, ReactNode } from "react";
import { Count } from "@/components/marks";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";
import { WithTooltip } from "./property-row";

/**
 * A section of the detail panel's content (docs/design.md section 6.5): a 28 px header with the
 * section's name in UI size and weight 600, an optional count right after it and the section's
 * action at the right, then the content. A section with nothing in it is its header alone.
 */
export function PanelSection({
  title,
  count,
  action,
  children,
  className,
}: {
  title: string;
  count?: ReactNode;
  action?: ReactNode;
  children?: ReactNode;
  className?: string;
}) {
  return (
    <div className={cn("flex flex-col gap-1", className)} data-slot="panel-section">
      <div className="flex h-7 items-center justify-between gap-2" data-slot="panel-section-header">
        <div className="flex min-w-0 items-baseline gap-1.5">
          <h3 className="font-semibold text-foreground text-ui">{title}</h3>
          {count === undefined ? null : <Count>{count}</Count>}
        </div>
        {action}
      </div>
      {children}
    </div>
  );
}

/** A section's add action: a ghost icon button, 28 px, named by its label in a tooltip. */
export function PanelSectionAdd({
  label,
  ...props
}: { label: string } & Omit<ComponentProps<typeof Button>, "children" | "aria-label">) {
  return (
    <WithTooltip label={label}>
      <Button aria-label={label} size="icon-sm" variant="ghost" {...props}>
        <PlusIcon />
      </Button>
    </WithTooltip>
  );
}
