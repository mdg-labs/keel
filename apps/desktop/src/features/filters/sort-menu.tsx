import { ArrowDownIcon, ArrowUpIcon, ArrowUpToLineIcon, XIcon } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Popover, PopoverPopup, PopoverTrigger } from "@/components/ui/popover";
import {
  addSort,
  type ListSort,
  SORT_COLUMNS,
  type SortColumn,
} from "@/features/list/list-search";
import { MAX_SORT_KEYS } from "./ast";

export const SORT_LABELS: Record<SortColumn, string> = {
  rank: "Project order",
  title: "Title",
  status: "Status",
  priority: "Priority",
  start_date: "Start date",
  due_date: "Due date",
  created_at: "Created",
  updated_at: "Updated",
};

/**
 * The keys the list is sorted by, in order: each can change direction, move to the front or be
 * removed, and more can be added up to `MAX_SORT_KEYS`. The column headers of the list change the
 * same keys.
 */
export function SortMenu({
  sorts,
  onChange,
}: {
  sorts: readonly ListSort[];
  onChange: (sorts: ListSort[]) => void;
}) {
  const full = sorts.length >= MAX_SORT_KEYS;
  const remaining = SORT_COLUMNS.filter((column) => !sorts.some((sort) => sort.column === column));
  return (
    <Popover>
      <PopoverTrigger render={<Button size="sm" variant="outline" />}>
        {sorts.length > 0 ? `Sort (${sorts.length})` : "Sort"}
      </PopoverTrigger>
      <PopoverPopup align="end">
        <div className="flex w-72 max-w-full flex-col gap-3">
          {sorts.length === 0 ? (
            <p className="text-muted-foreground text-sm">In the order of the project.</p>
          ) : (
            <ol aria-label="Sort keys" className="flex flex-col gap-1">
              {sorts.map((sort, index) => {
                const label = SORT_LABELS[sort.column];
                return (
                  <li className="flex items-center gap-1 text-sm" key={sort.column}>
                    <span className="min-w-0 flex-1 truncate">
                      {index + 1}. {label}
                    </span>
                    <Button
                      aria-label={`${label}: ${sort.direction}, change direction`}
                      onClick={() =>
                        onChange(
                          sorts.map((candidate, at) =>
                            at === index
                              ? {
                                  ...candidate,
                                  direction:
                                    candidate.direction === "ascending" ? "descending" : "ascending",
                                }
                              : candidate,
                          ),
                        )
                      }
                      size="icon-xs"
                      variant="ghost"
                    >
                      {sort.direction === "ascending" ? <ArrowUpIcon /> : <ArrowDownIcon />}
                    </Button>
                    <Button
                      aria-label={`Move ${label} first`}
                      disabled={index === 0}
                      onClick={() => onChange([sort, ...sorts.filter((_, at) => at !== index)])}
                      size="icon-xs"
                      variant="ghost"
                    >
                      <ArrowUpToLineIcon />
                    </Button>
                    <Button
                      aria-label={`Remove ${label}`}
                      onClick={() => onChange(sorts.filter((_, at) => at !== index))}
                      size="icon-xs"
                      variant="ghost"
                    >
                      <XIcon />
                    </Button>
                  </li>
                );
              })}
            </ol>
          )}
          {full ? (
            <p className="text-muted-foreground text-sm" role="status">
              A sort has at most {MAX_SORT_KEYS} keys.
            </p>
          ) : (
            <div className="flex flex-col gap-1">
              <p className="font-medium text-sm">Add a sort key</p>
              <div className="flex flex-wrap gap-1">
                {remaining.map((column) => (
                  <Button
                    key={column}
                    onClick={() => {
                      const next = addSort(sorts, column);
                      if (next) onChange(next);
                    }}
                    size="xs"
                    variant="outline"
                  >
                    {SORT_LABELS[column]}
                  </Button>
                ))}
              </div>
            </div>
          )}
        </div>
      </PopoverPopup>
    </Popover>
  );
}
