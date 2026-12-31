import { Input } from "@/components/ui/input";
import {
  NumberField,
  NumberFieldDecrement,
  NumberFieldGroup,
  NumberFieldIncrement,
  NumberFieldInput,
} from "@/components/ui/number-field";
import { cn } from "@/lib/utils";
import { GHOST_FIELD, WithTooltip } from "../property-row";
import { type EditorProps, useDraft } from "./field-value";

/** The steppers of a number field, narrow so that the number keeps its room in a property row. */
const STEP = "px-1.5 in-data-[size=sm]:px-1.5";

/**
 * A text field (or, with `type="url"`, the address of a URL field): what is typed is sent when
 * the input loses focus or Enter is pressed (an Enter that confirms an input method's candidate
 * is not one), and an empty input clears the value. A refused edit puts the held value back;
 * Escape does the same before anything is sent. When `disabled` the input is read-only: the value
 * stays selectable and nothing is sent.
 */
export function TextEditor({
  field,
  value,
  onSet,
  invalid,
  disabled,
  type = "text",
}: EditorProps<string> & { type?: "text" | "url" }) {
  const draft = useDraft(value);

  async function commit() {
    if (disabled || draft.value === value) return;
    if (!(await onSet(draft.value === "" ? null : draft.value))) draft.reset();
  }

  return (
    <Input
      aria-invalid={invalid}
      aria-label={field.name}
      className={GHOST_FIELD}
      onBlur={() => void commit()}
      onChange={(event) => draft.edit(event.target.value)}
      onKeyDown={(event) => {
        if (event.key === "Enter" && !event.nativeEvent.isComposing) event.currentTarget.blur();
        if (event.key === "Escape" && draft.value !== value) {
          event.stopPropagation();
          draft.reset();
        }
      }}
      placeholder="None"
      readOnly={disabled}
      size="sm"
      type={type}
      value={draft.value}
    />
  );
}

/**
 * A number field: a typed number is sent when the input loses focus or Enter is pressed (not an
 * Enter that confirms an input method's candidate), a stepped one when the step is made, and an
 * empty input clears the value.
 */
export function NumberEditor({ field, value, onSet, invalid, disabled }: EditorProps<number | null>) {
  const draft = useDraft(value);

  async function commit(next: number | null) {
    if (disabled) return;
    if (next === value) {
      draft.reset();
      return;
    }
    if (!(await onSet(next))) draft.reset();
  }

  return (
    <NumberField
      disabled={disabled}
      onValueChange={(next) => draft.edit(next)}
      onValueCommitted={(next) => void commit(next)}
      size="sm"
      value={draft.value}
    >
      <NumberFieldGroup className={cn(GHOST_FIELD, "focus-within:bg-background")}>
        <WithTooltip label={`Decrease ${field.name}`}>
          <NumberFieldDecrement aria-label={`Decrease ${field.name}`} className={STEP} />
        </WithTooltip>
        <NumberFieldInput
          aria-invalid={invalid}
          aria-label={field.name}
          className="px-0 text-left placeholder:text-muted-foreground"
          onKeyDown={(event) => {
            if (event.key === "Enter" && !event.nativeEvent.isComposing) event.currentTarget.blur();
          }}
          placeholder="None"
        />
        <WithTooltip label={`Increase ${field.name}`}>
          <NumberFieldIncrement aria-label={`Increase ${field.name}`} className={STEP} />
        </WithTooltip>
      </NumberFieldGroup>
    </NumberField>
  );
}
