import type { ReactElement } from "react";
import {
  Select,
  SelectItem,
  SelectPopup,
  SelectPrimitive,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import type { Priority } from "@/lib/bindings.gen";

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
  return (
    <Select
      items={ITEMS}
      onOpenChange={onOpenChange}
      onValueChange={(next) => {
        if (next === null) return;
        const priority = next === NONE ? null : (next as Priority);
        if (priority !== value) onChange(priority);
      }}
      open={open}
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
            {item.label}
          </SelectItem>
        ))}
      </SelectPopup>
    </Select>
  );
}
