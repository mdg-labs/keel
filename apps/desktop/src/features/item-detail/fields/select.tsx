import { Chip } from "@/components/marks";
import { Select, SelectItem, SelectPopup, SelectTrigger, SelectValue } from "@/components/ui/select";
import { cn } from "@/lib/utils";
import { NoValue } from "../property-row";
import { type EditorProps, liveOptions, optionLabel, useDraft } from "./field-value";

const NONE = "none";

/** A select as a ghost value button, like the built-in properties': no border, no chevron. */
const TRIGGER =
  "w-auto min-w-0 max-w-full justify-start rounded-control border-transparent bg-transparent px-2 text-ui shadow-none before:hidden hover:bg-accent sm:text-ui dark:bg-transparent [&_[data-slot=select-icon]]:hidden";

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
 * A multi select field: the chosen options as chips, and a popup that lists the live options with
 * a check on each chosen one. A deleted option the item holds is shown as deleted and removed by
 * unchecking it. Unchecking the last option clears the value.
 */
export function MultiSelectEditor({ field, value, onSet, invalid, disabled }: EditorProps<string[]>) {
  // What was chosen last is shown until the item is read again, so that the next choice adds to it.
  const draft = useDraft(value);
  const options = liveOptions(field).map((option) => ({ value: option.id, label: option.name }));
  // As stored as well as chosen: an unchecked deleted option leaves the list only when the item is
  // read without it, so that the list does not change under the choice that was just made.
  for (const id of [...value, ...draft.value]) {
    if (!options.some((option) => option.value === id)) {
      options.push({ value: id, label: optionLabel(field, id) });
    }
  }

  async function choose(next: string[]) {
    const chosen = options.map((option) => option.value).filter((id) => next.includes(id));
    draft.edit(chosen);
    if (!(await onSet(chosen.length === 0 ? null : chosen))) draft.reset();
  }

  return (
    <Select
      disabled={disabled}
      items={options}
      multiple
      onValueChange={(next: string[]) => void choose(next)}
      value={draft.value}
    >
      <SelectTrigger
        aria-invalid={invalid}
        aria-label={field.name}
        className={cn(TRIGGER, "py-0.5")}
        size="sm"
      >
        <SelectValue className="min-w-0">
          {(chosen: string[]) =>
            chosen.length === 0 ? (
              <NoValue />
            ) : (
              <span className="flex flex-wrap gap-1">
                {options
                  .filter((option) => chosen.includes(option.value))
                  .map((option) => (
                    <Chip className="min-w-0 max-w-full shrink" key={option.value}>
                      <span className="min-w-0 truncate">{option.label}</span>
                    </Chip>
                  ))}
              </span>
            )
          }
        </SelectValue>
      </SelectTrigger>
      <SelectPopup alignItemWithTrigger={false}>
        {options.length === 0 ? <p className="px-2 py-1 text-muted-foreground text-ui">No options</p> : null}
        {options.map((option) => (
          <SelectItem key={option.value} value={option.value}>
            {option.label}
          </SelectItem>
        ))}
      </SelectPopup>
    </Select>
  );
}
