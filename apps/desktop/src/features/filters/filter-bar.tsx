import { PlusIcon, XIcon } from "lucide-react";
import { type ReactNode, useState } from "react";
import { Button } from "@/components/ui/button";
import { Popover, PopoverPopup, PopoverTrigger } from "@/components/ui/popover";
import { useDetailLookups } from "@/features/item-detail/use-detail-lookups";
import type { NodeId } from "@/lib/bindings.gen";
import { canAdd, CONDITION_FIELDS, type Condition, type ConditionField } from "./ast";
import { ConditionEditor } from "./condition-editors";
import { describeCondition, FIELD_LABELS, type FilterLookups } from "./describe";

function ConditionChip({
  condition,
  lookups,
  onChange,
  onRemove,
}: {
  condition: Condition;
  lookups: FilterLookups;
  onChange: (condition: Condition) => void;
  onRemove: () => void;
}) {
  const [open, setOpen] = useState(false);
  const summary = describeCondition(condition, lookups);
  return (
    <li className="inline-flex items-center rounded-md border bg-background">
      <Popover onOpenChange={setOpen} open={open}>
        <PopoverTrigger render={<Button size="xs" variant="ghost" />}>{summary}</PopoverTrigger>
        <PopoverPopup align="start">
          <ConditionEditor
            field={condition.field}
            initial={condition}
            lookups={lookups}
            onApply={(next) => {
              onChange(next);
              setOpen(false);
            }}
          />
        </PopoverPopup>
      </Popover>
      <Button
        aria-label={`Remove filter: ${summary}`}
        onClick={onRemove}
        size="icon-xs"
        variant="ghost"
      >
        <XIcon />
      </Button>
    </li>
  );
}

function AddFilter({
  disabled,
  lookups,
  onAdd,
}: {
  disabled: boolean;
  lookups: FilterLookups;
  onAdd: (condition: Condition) => void;
}) {
  const [open, setOpen] = useState(false);
  const [field, setField] = useState<ConditionField | null>(null);
  return (
    <Popover
      onOpenChange={(next) => {
        setOpen(next);
        if (!next) setField(null);
      }}
      open={open}
    >
      <PopoverTrigger render={<Button disabled={disabled} size="sm" variant="outline" />}>
        <PlusIcon />
        Add filter
      </PopoverTrigger>
      <PopoverPopup align="start">
        {field === null ? (
          <div className="flex w-48 flex-col" role="group" aria-label="Filter by">
            {CONDITION_FIELDS.map((candidate) => (
              <Button
                className="justify-start"
                key={candidate}
                onClick={() => setField(candidate)}
                size="sm"
                variant="ghost"
              >
                {FIELD_LABELS[candidate]}
              </Button>
            ))}
          </div>
        ) : (
          <ConditionEditor
            field={field}
            lookups={lookups}
            onApply={(condition) => {
              onAdd(condition);
              setOpen(false);
              setField(null);
            }}
          />
        )}
      </PopoverPopup>
    </Popover>
  );
}

/**
 * The conditions that narrow the list or the board of a project, and what else belongs next to
 * them (`children`: the list's sort and group controls). The conditions are the caller's; the
 * bar offers no more once the query they make would outgrow the core's limits.
 */
export function FilterBar({
  projectId,
  conditions,
  onChange,
  children,
}: {
  projectId: NodeId;
  conditions: readonly Condition[];
  onChange: (conditions: Condition[]) => void;
  children?: ReactNode;
}) {
  const lookups = useDetailLookups(projectId);
  const room = canAdd(conditions);
  return (
    <div className="flex flex-col gap-2" role="group" aria-label="Filters">
      <div className="flex flex-wrap items-center gap-2">
        {lookups.error ? (
          // The list or the board below shows the same failure with its retry.
          <p className="text-muted-foreground text-sm">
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
                  onChange={(next) =>
                    onChange(conditions.map((candidate, at) => (at === index ? next : candidate)))
                  }
                  onRemove={() => onChange(conditions.filter((_, at) => at !== index))}
                />
              ))}
            </ul>
            <AddFilter
              disabled={lookups.isPending || !room}
              lookups={lookups}
              onAdd={(condition) => onChange([...conditions, condition])}
            />
            {conditions.length > 0 ? (
              <Button onClick={() => onChange([])} size="sm" variant="ghost">
                Clear filters
              </Button>
            ) : null}
          </>
        )}
        <div className="ms-auto flex items-center gap-2">{children}</div>
      </div>
      {room ? null : (
        <p className="text-muted-foreground text-sm" role="status">
          No more conditions fit: the query would be larger than the core accepts.
        </p>
      )}
    </div>
  );
}
