import { Input } from "@/components/ui/input";
import {
  NumberField,
  NumberFieldDecrement,
  NumberFieldGroup,
  NumberFieldIncrement,
  NumberFieldInput,
} from "@/components/ui/number-field";
import { type EditorProps, useDraft } from "./field-value";

/**
 * A text field (or, with `type="url"`, the address of a URL field): what is typed is sent when
 * the input loses focus or Enter is pressed, and an empty input clears the value. A refused
 * edit puts the held value back; Escape does the same before anything is sent.
 */
export function TextEditor({
  field,
  value,
  onSet,
  invalid,
  type = "text",
}: EditorProps<string> & { type?: "text" | "url" }) {
  const draft = useDraft(value);

  async function commit() {
    if (draft.value === value) return;
    if (!(await onSet(draft.value === "" ? null : draft.value))) draft.reset();
  }

  return (
    <Input
      aria-invalid={invalid}
      aria-label={field.name}
      onBlur={() => void commit()}
      onChange={(event) => draft.edit(event.target.value)}
      onKeyDown={(event) => {
        if (event.key === "Enter") event.currentTarget.blur();
        if (event.key === "Escape" && draft.value !== value) {
          event.stopPropagation();
          draft.reset();
        }
      }}
      type={type}
      value={draft.value}
    />
  );
}

/**
 * A number field: a typed number is sent when the input loses focus or Enter is pressed, a
 * stepped one when the step is made, and an empty input clears the value.
 */
export function NumberEditor({ field, value, onSet, invalid }: EditorProps<number | null>) {
  const draft = useDraft(value);

  async function commit(next: number | null) {
    if (next === value) {
      draft.reset();
      return;
    }
    if (!(await onSet(next))) draft.reset();
  }

  return (
    <NumberField
      onValueChange={(next) => draft.edit(next)}
      onValueCommitted={(next) => void commit(next)}
      value={draft.value}
    >
      <NumberFieldGroup>
        <NumberFieldDecrement aria-label={`Decrease ${field.name}`} />
        <NumberFieldInput
          aria-invalid={invalid}
          aria-label={field.name}
          onKeyDown={(event) => {
            if (event.key === "Enter") event.currentTarget.blur();
          }}
        />
        <NumberFieldIncrement aria-label={`Increase ${field.name}`} />
      </NumberFieldGroup>
    </NumberField>
  );
}
