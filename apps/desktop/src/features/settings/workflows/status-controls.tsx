import { Select, SelectItem, SelectPopup, SelectTrigger, SelectValue } from "@/components/ui/select";
import type { StatusCategory } from "@/lib/bindings.gen";
import { STATUS_CATEGORIES, STATUS_COLORS } from "./workflow-data";

/** The category of a status, chosen from the three the core knows. */
export function CategorySelect({
  label,
  value,
  onChange,
  invalid = false,
  disabled = false,
}: {
  label: string;
  value: StatusCategory;
  onChange: (category: StatusCategory) => void;
  invalid?: boolean;
  disabled?: boolean;
}) {
  return (
    <Select
      disabled={disabled}
      items={STATUS_CATEGORIES}
      onValueChange={(next) => {
        if (next !== null && next !== value) onChange(next as StatusCategory);
      }}
      value={value}
    >
      <SelectTrigger aria-invalid={invalid} aria-label={label}>
        <SelectValue />
      </SelectTrigger>
      <SelectPopup>
        {STATUS_CATEGORIES.map((category) => (
          <SelectItem key={category.value} value={category.value}>
            {category.label}
          </SelectItem>
        ))}
      </SelectPopup>
    </Select>
  );
}

/** The colour of a status, chosen from the fixed palette. */
export function ColorSelect({
  label,
  value,
  onChange,
}: {
  label: string;
  value: string;
  onChange: (color: string) => void;
}) {
  return (
    <Select
      items={STATUS_COLORS}
      onValueChange={(next) => {
        if (next !== null) onChange(next);
      }}
      value={value}
    >
      <SelectTrigger aria-label={label}>
        <SelectValue />
      </SelectTrigger>
      <SelectPopup>
        {STATUS_COLORS.map((color) => (
          <SelectItem key={color.value} value={color.value}>
            <span className="flex items-center gap-2">
              <span
                aria-hidden
                className="size-2 shrink-0 rounded-full"
                style={{ backgroundColor: color.value }}
              />
              {color.label}
            </span>
          </SelectItem>
        ))}
      </SelectPopup>
    </Select>
  );
}
