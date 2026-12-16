import { Skeleton } from "@/components/ui/skeleton";
import { Delayed } from "@/features/shell/states";

/** The classes of the bordered group of rows, the same as `SettingsSection` draws. */
const ROW_GROUP = "m-0 flex list-none flex-col divide-y overflow-hidden rounded-card border p-0";

const SKELETON_ROWS = ["first", "second", "third"] as const;

/**
 * Skeleton rows in the metrics of a settings row, drawn only once a wait has lasted long enough to
 * be noticed (docs/design.md section 6.9).
 */
export function LoadingRows({ label }: { label: string }) {
  return (
    <Delayed>
      <div aria-label={label} role="status">
        <ul className={ROW_GROUP}>
          {SKELETON_ROWS.map((row) => (
            <li className="flex min-h-11 items-center gap-3 px-4 py-2" key={row}>
              <Skeleton className="size-3.5 shrink-0 rounded-full" />
              <span className="flex min-w-0 flex-1 flex-col gap-1">
                <Skeleton className="h-3.5 w-40" />
                <Skeleton className="h-3 w-56" />
              </span>
            </li>
          ))}
        </ul>
      </div>
    </Delayed>
  );
}
