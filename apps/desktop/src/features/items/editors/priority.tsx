import { Select, SelectItem, SelectPopup, SelectTrigger, SelectValue } from "@/components/ui/select";
import type { Priority } from "@/lib/bindings.gen";

const NONE = "none";

const ITEMS: { value: Priority | typeof NONE; label: string }[] = [
  { value: NONE, label: "No priority" },
  { value: "low", label: "Low" },
  { value: "medium", label: "Medium" },
  { value: "high", label: "High" },
  { value: "urgent", label: "Urgent" },
];

/** The priority of an item; choosing "No priority" clears it (`null`). */
export function PriorityEditor({
  value,
  onChange,
}: {
  value: Priority | null;
  onChange: (priority: Priority | null) => void;
}) {
  return (
    <Select
      items={ITEMS}
      onValueChange={(next) => {
        if (next === null) return;
        const priority = next === NONE ? null : (next as Priority);
        if (priority !== value) onChange(priority);
      }}
      value={value ?? NONE}
    >
      <SelectTrigger aria-label="Priority">
        <SelectValue />
      </SelectTrigger>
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
