import {
  CalendarCheckIcon,
  CalendarPlusIcon,
  CircleDotIcon,
  FunnelIcon,
  ListChecksIcon,
  ShapesIcon,
  SignalIcon,
  TypeIcon,
  UserIcon,
  XIcon,
} from "lucide-react";
import { type ComponentType, useRef, useState } from "react";
import { Chip } from "@/components/marks";
import { Button } from "@/components/ui/button";
import { Menu, MenuGroup, MenuItem, MenuPopup, MenuTrigger } from "@/components/ui/menu";
import { Popover, PopoverPopup, PopoverTrigger } from "@/components/ui/popover";
import { Tooltip, TooltipPopup, TooltipTrigger } from "@/components/ui/tooltip";
import { useDetailLookups } from "@/features/item-detail/use-detail-lookups";
import type { NodeId } from "@/lib/bindings.gen";
import { cn } from "@/lib/utils";
import {
  canAdd,
  CONDITION_FIELDS,
  type Condition,
  type ConditionField,
  fitsLimits,
} from "./ast";
import { ConditionEditor } from "./condition-editors";
import { describeCondition, FIELD_LABELS, type FilterLookups } from "./describe";
import { ToolbarButton, ToolbarControlContent, ToolbarTip } from "./toolbar-control";

const FIELD_ICONS: Record<ConditionField, ComponentType<{ className?: string }>> = {
  status: CircleDotIcon,
  category: ListChecksIcon,
  assignee: UserIcon,
  priority: SignalIcon,
  kind: ShapesIcon,
  start: CalendarPlusIcon,
  due: CalendarCheckIcon,
  title: TypeIcon,
};

/** The two halves of a condition's chip: the text that opens the editor and the button that removes it. */
const CHIP_PART =
  "relative inline-flex h-full cursor-pointer items-center outline-none hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset after:absolute after:inset-x-0 after:-inset-y-1 after:content-['']";

/**
 * One condition as a chip. `onChange` returns false when it refused the edit; the editor then
 * stays open and says why.
 */
function ConditionChip({
  condition,
  lookups,
  onChange,
  onRemove,
}: {
  condition: Condition;
  lookups: FilterLookups;
  onChange: (condition: Condition) => boolean;
  onRemove: () => void;
}) {
  const [open, setOpen] = useState(false);
  const [refused, setRefused] = useState(false);
  const summary = describeCondition(condition, lookups);
  return (
    <li className="inline-flex max-w-full">
      <Chip className="max-w-full gap-0 px-0">
        <Popover
          onOpenChange={(next) => {
            setOpen(next);
            setRefused(false);
          }}
          open={open}
        >
          <PopoverTrigger
            className={cn(CHIP_PART, "min-w-0 rounded-s-[5px] ps-1.5 pe-1")}
            title={summary}
          >
            <span className="truncate">{summary}</span>
          </PopoverTrigger>
          <PopoverPopup align="start">
            <ConditionEditor
              field={condition.field}
              initial={condition}
              lookups={lookups}
              onApply={(next) => {
                if (onChange(next)) setOpen(false);
                else setRefused(true);
              }}
            />
            {refused ? (
              <p className="mt-2 text-muted-foreground text-xs" role="alert">
                This change does not fit: the query would be larger than the core accepts.
              </p>
            ) : null}
          </PopoverPopup>
        </Popover>
        <Tooltip>
          <TooltipTrigger
            render={
              <button
                aria-label={`Remove filter: ${summary}`}
                className={cn(CHIP_PART, "rounded-e-[5px] px-1")}
                onClick={onRemove}
                type="button"
              />
            }
          >
            <XIcon aria-hidden />
          </TooltipTrigger>
          <TooltipPopup side="bottom">Remove filter</TooltipPopup>
        </Tooltip>
      </Chip>
    </li>
  );
}

/**
 * The toolbar's Filter control (docs/design.md section 6.8): a menu of the fields a condition can
 * look at, then that field's editor, with the number of active conditions as its count. It is
 * disabled while the project's workflow and people load, when they could not be loaded, and when
 * no further condition fits in the query the core accepts.
 */
export function FilterControl({
  projectId,
  conditions,
  onChange,
}: {
  projectId: NodeId;
  conditions: readonly Condition[];
  onChange: (conditions: Condition[]) => void;
}) {
  const lookups = useDetailLookups(projectId);
  const [field, setField] = useState<ConditionField | null>(null);
  const button = useRef<HTMLButtonElement>(null);
  const disabled = lookups.isPending || lookups.error !== null || !canAdd(conditions);
  const active = conditions.length > 0;
  return (
    <>
      <Menu>
        <ToolbarTip
          tip="Filter items"
          trigger={
            <MenuTrigger
              disabled={disabled}
              render={<ToolbarButton active={active} ref={button} />}
            />
          }
        >
          <ToolbarControlContent
            icon={<FunnelIcon className="size-3.5" />}
            name="Filter"
            setting={active ? conditions.length : undefined}
          />
        </ToolbarTip>
        <MenuPopup align="end" finalFocus={false}>
          <MenuGroup aria-label="Filter by">
            {CONDITION_FIELDS.map((candidate) => {
              const Icon = FIELD_ICONS[candidate];
              return (
                <MenuItem key={candidate} onClick={() => setField(candidate)}>
                  <Icon />
                  {FIELD_LABELS[candidate]}
                </MenuItem>
              );
            })}
          </MenuGroup>
        </MenuPopup>
      </Menu>
      <Popover
        onOpenChange={(open) => {
          if (!open) setField(null);
        }}
        open={field !== null}
      >
        <PopoverPopup align="end" anchor={button} finalFocus={button}>
          {field === null ? null : (
            <ConditionEditor
              field={field}
              lookups={lookups}
              onApply={(condition) => {
                onChange([...conditions, condition]);
                setField(null);
              }}
            />
          )}
        </PopoverPopup>
      </Popover>
    </>
  );
}

/**
 * The active conditions as a line of their own under the toolbar: one chip each, which opens the
 * condition's editor and has a button that removes it, and "Clear filters" at the end. The line is
 * not there without a condition. The conditions are the caller's; the control offers no more once
 * the query they make would outgrow the core's limits, and the line says so. An edit that would
 * make the query outgrow them is refused in the chip's editor, and nothing else is removed.
 */
export function ActiveFilters({
  projectId,
  conditions,
  onChange,
}: {
  projectId: NodeId;
  conditions: readonly Condition[];
  onChange: (conditions: Condition[]) => void;
}) {
  const lookups = useDetailLookups(projectId);
  if (conditions.length === 0) return null;
  return (
    <div
      aria-label="Filters"
      className="flex shrink-0 flex-wrap items-center gap-x-1.5 gap-y-1 border-b px-3 py-1"
      role="group"
    >
      {lookups.error ? (
        // The list or the board below shows the same failure with its retry.
        <p className="text-muted-foreground text-ui">
          The filters are not available until the project's workflow and people are loaded.
        </p>
      ) : (
        <>
          <ul aria-label="Active filters" className="contents">
            {conditions.map((condition, index) => (
              <ConditionChip
                condition={condition}
                // The conditions have no identity of their own: the same one twice is allowed.
                key={index}
                lookups={lookups}
                onChange={(next) => {
                  const edited = conditions.map((candidate, at) => (at === index ? next : candidate));
                  if (!fitsLimits(edited)) return false;
                  onChange(edited);
                  return true;
                }}
                onRemove={() => onChange(conditions.filter((_, at) => at !== index))}
              />
            ))}
          </ul>
          <Button
            className="ms-auto text-ui sm:text-ui"
            onClick={() => onChange([])}
            size="sm"
            variant="ghost"
          >
            Clear filters
          </Button>
        </>
      )}
      {canAdd(conditions) ? null : (
        <p className="basis-full text-muted-foreground text-ui" role="status">
          No more conditions fit: the query would be larger than the core accepts.
        </p>
      )}
    </div>
  );
}
