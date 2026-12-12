import { Badge, type BadgeProps } from "@/components/ui/badge";
import type { Priority } from "@/lib/bindings.gen";

const PRIORITIES: Record<Priority, { label: string; variant: BadgeProps["variant"] }> = {
  low: { label: "Low", variant: "secondary" },
  medium: { label: "Medium", variant: "info" },
  high: { label: "High", variant: "warning" },
  urgent: { label: "Urgent", variant: "error" },
};

/** An item's priority; an item without one shows a dash. */
export function PriorityBadge({ priority }: { priority: Priority | null }) {
  if (!priority) return <span className="text-muted-foreground">&mdash;</span>;
  const { label, variant } = PRIORITIES[priority];
  return <Badge variant={variant}>{label}</Badge>;
}
