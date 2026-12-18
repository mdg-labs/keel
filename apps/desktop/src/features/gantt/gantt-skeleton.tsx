import { Skeleton } from "@/components/ui/skeleton";
import { Delayed } from "@/features/shell/states";
import { cn } from "@/lib/utils";

const TITLES = ["w-2/5", "w-3/5", "w-1/3", "w-1/2"];
const BARS = ["ms-[8%] w-[30%]", "ms-[22%] w-[24%]", "ms-[40%] w-[34%]", "ms-[12%] w-[18%]"];

/**
 * What stands in for the chart while it loads (docs/design.md section 6.12 and 6.9): the 28 px
 * header line, then rows of 32 px in the grid with a bar-shaped skeleton in the timeline beside
 * each. The caller draws it after 200 ms.
 */
export function GanttSkeleton() {
  return (
    <div aria-hidden className="flex min-h-0 flex-1 flex-col" data-slot="gantt-skeleton">
      <div className="flex h-7 shrink-0 items-center gap-2 border-b px-3">
        <Skeleton className="h-3 w-16" />
      </div>
      <div className="flex min-h-0 flex-1">
        <div className="flex w-105 shrink-0 flex-col border-e">
          {Array.from({ length: 10 }, (_, row) => (
            <div className="flex h-8 items-center gap-2 border-b px-3" key={row}>
              <Skeleton className="size-3.5 shrink-0" />
              <Skeleton className={cn("h-3.5", TITLES[row % TITLES.length])} />
            </div>
          ))}
        </div>
        <div className="flex min-w-0 flex-1 flex-col">
          {Array.from({ length: 10 }, (_, row) => (
            <div className="flex h-8 items-center border-b" key={row}>
              <Skeleton className={cn("h-5.5 rounded-md", BARS[row % BARS.length])} />
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}

/** The skeleton of the chart, drawn once the wait has lasted 200 ms (docs/design.md section 6.9). */
export function GanttLoading() {
  return (
    <Delayed>
      <div aria-label="Loading timeline" className="flex min-h-0 flex-1 flex-col" role="status">
        <GanttSkeleton />
      </div>
    </Delayed>
  );
}
