import { Skeleton } from "@/components/ui/skeleton";
import { cn } from "@/lib/utils";
import { COLUMNS } from "./columns";
import { ROW } from "./row-layout";

/** How wide the skeleton of each zone is: a mark, a key, a title that takes the rest, and so on. */
const WIDTHS: Record<string, string> = {
  priority: "size-3.5",
  key: "h-3 w-14",
  kind: "size-3.5",
  title: "h-3.5 w-3/5",
  status: "h-3.5 w-20",
  assignees: "size-5 rounded-full",
  start: "h-5.5 w-24",
  due: "h-5.5 w-24",
};

/** Rows in the shape of the list's rows, with the same zones and the same 36 px. */
export function SkeletonRows({ count }: { count: number }) {
  return Array.from({ length: count }, (_, row) => (
    <div aria-hidden className={ROW} key={row}>
      {COLUMNS.map((column) => (
        <div className={column.zone} key={column.id}>
          <Skeleton className={cn("rounded-md", WIDTHS[column.id])} />
        </div>
      ))}
    </div>
  ));
}
