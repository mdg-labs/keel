import { Checkbox } from "@/components/ui/checkbox";
import { CheckboxGroup } from "@/components/ui/checkbox-group";
import { Label } from "@/components/ui/label";
import { Select, SelectItem, SelectPopup, SelectTrigger, SelectValue } from "@/components/ui/select";
import { NoValue } from "../property-row";
import { type EditorProps, liveOptions, optionLabel } from "./field-value";

const NONE = "none";

/** A select as a ghost value button, like the built-in properties': no border, no chevron. */
const TRIGGER =
  "w-auto min-w-0 max-w-full justify-start rounded-control border-transparent bg-transparent text-ui shadow-none before:hidden hover:bg-accent sm:text-ui dark:bg-transparent [&_[data-slot=select-icon]]:hidden";

/**
 * A single select field over the live options. Choosing "None" clears it; an option the item
 * holds that was deleted is shown as deleted and cannot be chosen again.
 */
export function SingleSelectEditor({
  field,
  value,
  onSet,
  invalid,
  disabled,
}: EditorProps<string | null>) {
  const items = [
    { value: NONE, label: "None", disabled: false },
    ...liveOptions(field).map((option) => ({ value: option.id, label: option.name, disabled: false })),
  ];
  if (value !== null && !items.some((item) => item.value === value)) {
    items.push({ value, label: optionLabel(field, value), disabled: true });
  }
  return (
    <Select
      disabled={disabled}
      items={items}
      onValueChange={(next) => {
        if (next === null || next === (value ?? NONE)) return;
        void onSet(next === NONE ? null : next);
      }}
      value={value ?? NONE}
    >
      <SelectTrigger
        aria-invalid={invalid}
        aria-label={field.name}
        className={TRIGGER}
        size="sm"
      >
        <SelectValue className="flex-none">
          {(current: string | null) =>
            current === null || current === NONE ? (
              <NoValue />
            ) : (
              (items.find((item) => item.value === current)?.label ?? current)
            )
          }
        </SelectValue>
      </SelectTrigger>
      <SelectPopup>
        {items.map((item) => (
          <SelectItem disabled={item.disabled} key={item.value} value={item.value}>
            {item.label}
          </SelectItem>
        ))}
      </SelectPopup>
    </Select>
  );
}

/**
 * A multi select field: one checkbox per live option, and one for each deleted option the item
 * holds, shown as deleted and removed by unchecking it. Unchecking the last option clears the value.
 */
export function MultiSelectEditor({ field, value, onSet, invalid, disabled }: EditorProps<string[]>) {
  const options = liveOptions(field).map((option) => ({ id: option.id, label: option.name }));
  for (const id of value) {
    if (!options.some((option) => option.id === id)) options.push({ id, label: optionLabel(field, id) });
  }
  return (
    <CheckboxGroup
      aria-invalid={invalid}
      className="gap-1.5 py-1"
      aria-label={field.name}
      disabled={disabled}
      onValueChange={(next) => {
        const chosen = options.map((option) => option.id).filter((id) => next.includes(id));
        void onSet(chosen.length === 0 ? null : chosen);
      }}
      value={value}
    >
      {options.map((option) => (
        <Label className="text-ui sm:text-ui" key={option.id}>
          <Checkbox aria-invalid={invalid} value={option.id} />
          {option.label}
        </Label>
      ))}
    </CheckboxGroup>
  );
}
