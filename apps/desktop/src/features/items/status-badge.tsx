import { Badge } from "@/components/ui/badge";
import type { Status_Serialize } from "@/lib/bindings.gen";

/** The status an item is shown with: its name, beside a dot in the status's colour. */
export function StatusBadge({ status }: { status: Status_Serialize | null | undefined }) {
  if (!status) return <span className="text-muted-foreground">No status</span>;
  return (
    <Badge variant="outline">
      <span
        aria-hidden
        className="size-2 shrink-0 rounded-full"
        data-slot="status-color"
        style={{ backgroundColor: status.color }}
      />
      {status.name}
    </Badge>
  );
}
