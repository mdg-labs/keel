import type { ReactElement } from "react";
import { StatusMark } from "@/components/marks";
import {
  Select,
  SelectItem,
  SelectPopup,
  SelectPrimitive,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import type { StatusId, Status_Serialize } from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";

/**
 * Whether a workflow lets an item move from `from` to `to`: staying put is always fine, and a
 * workflow without an allow-list (`transitions` is null) allows every move between its statuses.
 */
export function transitionAllowed(
  transitions: readonly (readonly [StatusId, StatusId])[] | null,
  from: StatusId | null,
  to: StatusId,
): boolean {
  if (transitions === null || from === null || from === to) return true;
  return transitions.some(([source, target]) => source === from && target === to);
}

/**
 * The status of an item. `statuses` are the ones to offer, in display order; those the workflow's
 * allow-list does not let the item move to from `value` are shown disabled. `trigger`, `open` and
 * `onOpenChange` let a caller render its own trigger element (a list cell) and control the popup.
 * The trigger is disabled, and the popup stays closed, in a read-only workspace.
 */
export function StatusEditor({
  value,
  statuses,
  transitions,
  onChange,
  trigger,
  open,
  onOpenChange,
}: {
  value: StatusId | null;
  statuses: readonly Status_Serialize[];
  transitions: readonly (readonly [StatusId, StatusId])[] | null;
  onChange: (status: StatusId) => void;
  trigger?: ReactElement;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
}) {
  const readOnly = useReadOnly();
  const items = statuses.map((status) => ({ value: status.id, label: status.name }));
  return (
    <Select
      disabled={readOnly}
      items={items}
      onOpenChange={onOpenChange}
      onValueChange={(next) => {
        if (next !== null && next !== value) onChange(next);
      }}
      open={readOnly ? false : open}
      value={value}
    >
      {trigger ? (
        <SelectPrimitive.Trigger render={trigger} />
      ) : (
        <SelectTrigger aria-label="Status">
          <SelectValue placeholder="No status" />
        </SelectTrigger>
      )}
      <SelectPopup>
        {statuses.map((status) => (
          <SelectItem
            disabled={!transitionAllowed(transitions, value, status.id)}
            key={status.id}
            value={status.id}
          >
            <span className="flex items-center gap-2">
              <span aria-hidden className="inline-flex shrink-0">
                <StatusMark category={status.category} color={status.color} label={status.name} />
              </span>
              {status.name}
            </span>
          </SelectItem>
        ))}
      </SelectPopup>
    </Select>
  );
}
