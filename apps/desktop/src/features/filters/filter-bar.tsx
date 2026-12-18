import {
  CalendarCheckIcon,
  CalendarIcon,
  CalendarPlusIcon,
  ChevronsUpDownIcon,
  CircleDotIcon,
  FunnelIcon,
  HashIcon,
  LinkIcon,
  ListChecksIcon,
  ShapesIcon,
  SignalIcon,
  SquareCheckIcon,
  TypeIcon,
  UserIcon,
  XIcon,
} from "lucide-react";
import { type ComponentType, type ReactNode, useRef, useState } from "react";
import { Chip } from "@/components/marks";
import { Button } from "@/components/ui/button";
import {
  Menu,
  MenuGroup,
  MenuGroupLabel,
  MenuItem,
  MenuPopup,
  MenuSeparator,
  MenuTrigger,
} from "@/components/ui/menu";
import { Popover, PopoverPopup, PopoverTrigger } from "@/components/ui/popover";
import { Tooltip, TooltipPopup, TooltipTrigger } from "@/components/ui/tooltip";
import type { FieldDef_Serialize, FieldType, Filter_Deserialize, NodeId } from "@/lib/bindings.gen";
import { cn } from "@/lib/utils";
import {
  canAdd,
  CONDITION_FIELDS,
  type Condition,
  type ConditionField,
  fitsLimits,
} from "./ast";
import { ConditionEditor } from "./condition-editors";
import { CustomConditionEditor } from "./custom/custom-condition";
import { availability } from "./custom/ops";
import { describeCondition, FIELD_LABELS, type FilterLookups } from "./describe";
import { ToolbarButton, ToolbarControlContent, ToolbarTip } from "./toolbar-control";
import { useFilterLookups } from "./use-filter-lookups";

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

export const FIELD_TYPE_ICONS: Record<FieldType, ComponentType<{ className?: string }>> = {
  text: TypeIcon,
  number: HashIcon,
  date: CalendarIcon,
  single_select: ChevronsUpDownIcon,
  multi_select: ListChecksIcon,
  person: UserIcon,
  checkbox: SquareCheckIcon,
  url: LinkIcon,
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
  const apply = (next: Condition) => {
    if (onChange(next)) setOpen(false);
    else setRefused(true);
  };
  // A condition on a custom field the project does not offer (any more) cannot be edited, only removed.
  const found = condition.field === "custom" ? availability(condition, lookups.fields) : null;
  let editor: ReactNode = null;
  if (condition.field !== "custom") {
    editor = (
      <ConditionEditor
        field={condition.field}
        initial={condition}
        lookups={lookups}
        onApply={apply}
      />
    );
  } else if (found?.status === "ready") {
    editor = (
      <CustomConditionEditor
        def={found.def}
        initial={condition}
        onApply={apply}
        people={lookups.people}
      />
    );
  }
  return (
    <li className="inline-flex max-w-full">
      <Chip className="max-w-full gap-0 px-0">
        {editor === null ? (
          <span className="min-w-0 truncate ps-1.5 pe-1 text-muted-foreground" title={summary}>
            {summary}
          </span>
        ) : (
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
              {editor}
              {refused ? (
                <p className="mt-2 text-muted-foreground text-xs" role="alert">
                  This change does not fit: the query would be larger than the core accepts.
                </p>
              ) : null}
            </PopoverPopup>
          </Popover>
        )}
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

/** What the editor next to the Filter control is open on: a built-in property or one of the project's custom fields. */
type Target = { kind: "builtin"; field: ConditionField } | { kind: "custom"; def: FieldDef_Serialize };

/**
 * The toolbar's Filter control (docs/design.md section 6.8): a menu of the fields a condition can
 * look at, the built-in properties and then the project's custom fields, then that field's
 * editor, with the number of active conditions as its count. It is disabled while the project's
 * workflow and people load, when they could not be loaded, and when no further condition fits in
 * the query the core accepts. The custom fields load on their own: until they have, and when
 * they could not be loaded, the menu says so and offers the built-in properties.
 */
export function FilterControl({
  projectId,
  conditions,
  onChange,
  extras,
}: {
  projectId: NodeId;
  conditions: readonly Condition[];
  onChange: (conditions: Condition[]) => void;
  /** What the view adds to the filter, as room in the core's limits; the default fits every view but the calendar. */
  extras?: readonly Filter_Deserialize[];
}) {
  const lookups = useFilterLookups(projectId);
  const { customFields } = lookups;
  const [target, setTarget] = useState<Target | null>(null);
  const button = useRef<HTMLButtonElement>(null);
  const disabled = lookups.isPending || lookups.error !== null || !canAdd(conditions, extras);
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
                <MenuItem
                  key={candidate}
                  onClick={() => setTarget({ kind: "builtin", field: candidate })}
                >
                  <Icon />
                  {FIELD_LABELS[candidate]}
                </MenuItem>
              );
            })}
          </MenuGroup>
          {lookups.fields.status === "ready" && customFields.length === 0 ? null : (
            <>
              <MenuSeparator />
              {lookups.fields.status === "ready" ? (
                <MenuGroup>
                  <MenuGroupLabel>Custom fields</MenuGroupLabel>
                  {customFields.map((def) => {
                    const Icon = FIELD_TYPE_ICONS[def.field_type];
                    return (
                      <MenuItem key={def.id} onClick={() => setTarget({ kind: "custom", def })}>
                        <Icon />
                        {def.name}
                      </MenuItem>
                    );
                  })}
                </MenuGroup>
              ) : (
                <p className="px-2 py-1.5 text-muted-foreground text-xs" role="status">
                  {lookups.fields.status === "loading"
                    ? "Loading custom fields…"
                    : "The custom fields could not be loaded. The built-in conditions still work."}
                </p>
              )}
            </>
          )}
        </MenuPopup>
      </Menu>
      <Popover
        onOpenChange={(open) => {
          if (!open) setTarget(null);
        }}
        open={target !== null}
      >
        <PopoverPopup align="end" anchor={button} finalFocus={button}>
          {target === null ? null : target.kind === "custom" ? (
            <CustomConditionEditor
              def={target.def}
              onApply={(condition) => {
                onChange([...conditions, condition]);
                setTarget(null);
              }}
              people={lookups.people}
            />
          ) : (
            <ConditionEditor
              field={target.field}
              lookups={lookups}
              onApply={(condition) => {
                onChange([...conditions, condition]);
                setTarget(null);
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
  extras,
}: {
  projectId: NodeId;
  conditions: readonly Condition[];
  onChange: (conditions: Condition[]) => void;
  /** What the view adds to the filter, as room in the core's limits; the default fits every view but the calendar. */
  extras?: readonly Filter_Deserialize[];
}) {
  const lookups = useFilterLookups(projectId);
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
                  if (!fitsLimits(edited, extras)) return false;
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
      {canAdd(conditions, extras) ? null : (
        <p className="basis-full text-muted-foreground text-ui" role="status">
          No more conditions fit: the query would be larger than the core accepts.
        </p>
      )}
    </div>
  );
}
