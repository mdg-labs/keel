import { Input } from "@/components/ui/input";
import { NumberField, NumberFieldGroup, NumberFieldInput } from "@/components/ui/number-field";
import { cn } from "@/lib/utils";
import { GHOST_FIELD, NoValue, ValueButton } from "../property-row";
import { type EditorProps, useDraft, valueName } from "./field-value";
import { useInPlace } from "./in-place";

/**
 * A text field: what is typed is sent when the input loses focus or Enter is pressed (an Enter
 * that confirms an input method's candidate is not one), and an empty input clears the value. A
 * refused edit puts the held value back; Escape does the same before anything is sent. When
 * `disabled` the input is read-only: the value stays selectable and nothing is sent.
 */
export function TextEditor({ field, value, onSet, invalid, disabled }: EditorProps<string>) {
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
      type="text"
      value={draft.value}
    />
  );
}

/**
 * A number field: the number as a value button that becomes a field on activation. A typed number
 * is sent when the field is left or Enter is pressed (not an Enter that confirms an input method's
 * candidate), a stepped one (the arrow keys) when the step is made, and an empty field clears the
 * value. Escape sends nothing that was only typed.
 */
export function NumberEditor({ field, value, onSet, invalid, disabled }: EditorProps<number | null>) {
  const draft = useDraft(value);
  const place = useInPlace({ disabled, onCancel: draft.reset });

  async function commit(next: number | null) {
    if (disabled || place.cancelled.current) return;
    if (next === value) {
      draft.reset();
      return;
    }
    if (!(await onSet(next))) draft.reset();
  }

  if (!place.editing) {
    const shown = draft.value === null ? null : draft.value.toLocaleString();
    return (
      <ValueButton
        {...place.value}
        aria-invalid={invalid}
        aria-label={valueName(field.name, shown)}
        className="min-w-0 shrink aria-invalid:border-destructive/36"
        disabled={disabled}
      >
        {shown === null ? <NoValue /> : <span className="min-w-0 truncate tabular-nums">{shown}</span>}
      </ValueButton>
    );
  }

  return (
    <NumberField
      onValueChange={(next) => draft.edit(next)}
      onValueCommitted={(next) => void commit(next)}
      size="sm"
      value={draft.value}
    >
      <NumberFieldGroup className={cn(GHOST_FIELD, "focus-within:bg-background")}>
        <NumberFieldInput
          {...place.field}
          aria-invalid={invalid}
          aria-label={field.name}
          className="text-left placeholder:text-muted-foreground"
          placeholder="None"
        />
      </NumberFieldGroup>
    </NumberField>
  );
}
