import type { ReactElement } from "react";
import { PriorityMark } from "@/components/marks";
import {
  Select,
  SelectItem,
  SelectPopup,
  SelectPrimitive,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import type { Priority } from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";

const NONE = "none";

const ITEMS: { value: Priority | typeof NONE; label: string }[] = [
  { value: NONE, label: "No priority" },
  { value: "low", label: "Low" },
  { value: "medium", label: "Medium" },
  { value: "high", label: "High" },
  { value: "urgent", label: "Urgent" },
];

/**
 * The priority of an item; choosing "No priority" clears it (`null`). `trigger`, `open` and
 * `onOpenChange` let a caller render its own trigger element (a list cell) and control the popup.
 * The trigger is disabled, and the popup stays closed, in a read-only workspace.
 */
export function PriorityEditor({
  value,
  onChange,
  trigger,
  open,
  onOpenChange,
}: {
  value: Priority | null;
  onChange: (priority: Priority | null) => void;
  trigger?: ReactElement;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
}) {
  const readOnly = useReadOnly();
  return (
    <Select
      disabled={readOnly}
      items={ITEMS}
      onOpenChange={onOpenChange}
      onValueChange={(next) => {
        if (next === null) return;
        const priority = next === NONE ? null : (next as Priority);
        if (priority !== value) onChange(priority);
      }}
      open={readOnly ? false : open}
      value={value ?? NONE}
    >
      {trigger ? (
        <SelectPrimitive.Trigger render={trigger} />
      ) : (
        <SelectTrigger aria-label="Priority">
          <SelectValue />
        </SelectTrigger>
      )}
      <SelectPopup>
        {ITEMS.map((item) => (
          <SelectItem key={item.value} value={item.value}>
            <span className="flex items-center gap-2">
              <span aria-hidden className="inline-flex shrink-0">
                <PriorityMark priority={item.value === NONE ? null : item.value} />
              </span>
              {item.label}
            </span>
          </SelectItem>
        ))}
      </SelectPopup>
    </Select>
  );
}
