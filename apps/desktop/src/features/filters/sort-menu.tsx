import {
  ArrowDownIcon,
  ArrowUpDownIcon,
  ArrowUpIcon,
  ArrowUpToLineIcon,
  PlusIcon,
  XIcon,
} from "lucide-react";
import type { ReactElement } from "react";
import { Button } from "@/components/ui/button";
import { Popover, PopoverPopup, PopoverTrigger } from "@/components/ui/popover";
import { Tooltip, TooltipPopup, TooltipTrigger } from "@/components/ui/tooltip";
import {
  addSort,
  customColumn,
  customFieldOf,
  type ListSort,
  type ListSortColumn,
  SORT_COLUMNS,
  type SortColumn,
} from "@/features/list/list-search";
import type { NodeId } from "@/lib/bindings.gen";
import { MAX_SORT_KEYS } from "./ast";
import { type CustomFieldLookup, isSortable } from "./custom/ops";
import { useProjectFields } from "./custom/use-project-fields";
import { FIELD_UNAVAILABLE } from "./describe";
import { ToolbarButton, ToolbarControlContent, ToolbarTip } from "./toolbar-control";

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

/** What a custom sort key is called while the project's fields are not known. */
const FIELD_UNKNOWN_KEY = "Custom field";

/** The name of a sort key: a built-in column's, a custom field's, or what stands in for a field the project does not offer. */
export function sortLabel(column: ListSortColumn, fields: CustomFieldLookup): string {
  const field = customFieldOf(column);
  if (field === null) return SORT_LABELS[column as SortColumn];
  if (fields.status !== "ready") return FIELD_UNKNOWN_KEY;
  const def = fields.byId.get(field);
  return def && isSortable(def.field_type) ? def.name : FIELD_UNAVAILABLE;
}

/** A button of a sort key's row: icon only, 28 px, named by its tooltip and its label. */
function RowAction({
  label,
  tip,
  disabled,
  onClick,
  children,
}: {
  label: string;
  tip: string;
  disabled?: boolean;
  onClick: () => void;
  children: ReactElement;
}) {
  return (
    <Tooltip>
      <TooltipTrigger
        render={
          <Button
            aria-label={label}
            disabled={disabled}
            onClick={onClick}
            size="icon-sm"
            variant="ghost"
          />
        }
      >
        {children}
      </TooltipTrigger>
      <TooltipPopup side="bottom">{tip}</TooltipPopup>
    </Tooltip>
  );
}

/**
 * The toolbar's Sort control: the keys the list is sorted by, in order, as rows that can change
 * direction, move to the front or be removed, and more can be added up to `MAX_SORT_KEYS`. Its
 * count is the number of keys. The column headers of the list change the same keys.
 */
export function SortMenu({
  projectId,
  sorts,
  onChange,
}: {
  projectId: NodeId;
  sorts: readonly ListSort[];
  onChange: (sorts: ListSort[]) => void;
}) {
  const { lookup, list } = useProjectFields(projectId);
  const full = sorts.length >= MAX_SORT_KEYS;
  const remaining: { column: ListSortColumn; label: string }[] = SORT_COLUMNS.filter(
    (column) => !sorts.some((sort) => sort.column === column),
  ).map((column) => ({ column, label: SORT_LABELS[column] }));
  const custom = list
    .filter((def) => isSortable(def.field_type))
    .map((def) => ({ column: customColumn(def.id), label: def.name }))
    .filter(({ column }) => !sorts.some((sort) => sort.column === column));
  const addKey = ({ column, label }: { column: ListSortColumn; label: string }) => (
    <Button
      className="h-8 w-full justify-start px-2 font-normal text-ui sm:h-8 sm:text-ui"
      key={column}
      onClick={() => {
        const next = addSort(sorts, column);
        if (next) onChange(next);
      }}
      size="sm"
      variant="ghost"
    >
      <PlusIcon className="size-3.5 text-muted-foreground" />
      {label}
    </Button>
  );
  return (
    <Popover>
      <ToolbarTip
        tip="Sort items"
        trigger={<PopoverTrigger render={<ToolbarButton active={sorts.length > 0} />} />}
      >
        <ToolbarControlContent
          icon={<ArrowUpDownIcon className="size-3.5" />}
          name="Sort"
          setting={sorts.length > 0 ? sorts.length : undefined}
        />
      </ToolbarTip>
      <PopoverPopup align="end">
        <div className="flex w-72 max-w-full flex-col gap-2">
          {sorts.length === 0 ? (
            <p className="px-2 text-muted-foreground text-ui">In the order of the project.</p>
          ) : (
            <ol aria-label="Sort keys" className="flex flex-col">
              {sorts.map((sort, index) => {
                const label = sortLabel(sort.column, lookup);
                return (
                  <li
                    className="flex min-h-8 items-center gap-1 rounded-sm ps-2 text-ui"
                    key={sort.column}
                  >
                    <span className="min-w-0 flex-1 truncate">
                      {index + 1}. {label}
                    </span>
                    <RowAction
                      label={`${label}: ${sort.direction}, change direction`}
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
                      tip={sort.direction === "ascending" ? "Ascending" : "Descending"}
                    >
                      {sort.direction === "ascending" ? (
                        <ArrowUpIcon className="size-3.5" />
                      ) : (
                        <ArrowDownIcon className="size-3.5" />
                      )}
                    </RowAction>
                    <RowAction
                      disabled={index === 0}
                      label={`Move ${label} first`}
                      onClick={() => onChange([sort, ...sorts.filter((_, at) => at !== index)])}
                      tip="Move first"
                    >
                      <ArrowUpToLineIcon className="size-3.5" />
                    </RowAction>
                    <RowAction
                      label={`Remove ${label}`}
                      onClick={() => onChange(sorts.filter((_, at) => at !== index))}
                      tip="Remove"
                    >
                      <XIcon className="size-3.5" />
                    </RowAction>
                  </li>
                );
              })}
            </ol>
          )}
          {full ? (
            <p className="px-2 text-muted-foreground text-ui" role="status">
              A sort has at most {MAX_SORT_KEYS} keys.
            </p>
          ) : (
            <div className="flex flex-col" role="group" aria-labelledby="add-sort-key">
              <p className="px-2 py-1 font-medium text-muted-foreground text-xs" id="add-sort-key">
                Add a sort key
              </p>
              {remaining.map(addKey)}
              {lookup.status === "ready" ? (
                custom.length > 0 ? (
                  <>
                    <p className="px-2 py-1 font-medium text-muted-foreground text-xs">
                      Custom fields
                    </p>
                    {custom.map(addKey)}
                  </>
                ) : null
              ) : (
                <p className="px-2 py-1 text-muted-foreground text-xs" role="status">
                  {lookup.status === "loading"
                    ? "Loading custom fields…"
                    : "The custom fields could not be loaded. The built-in keys still work."}
                </p>
              )}
            </div>
          )}
        </div>
      </PopoverPopup>
    </Popover>
  );
}
