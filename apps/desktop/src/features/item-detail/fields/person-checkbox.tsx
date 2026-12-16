import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { PersonEditor } from "@/features/items/editors/assignees";
import type { PersonId, Person_Serialize } from "@/lib/bindings.gen";
import { GHOST_FIELD } from "../property-row";
import type { EditorProps } from "./field-value";

/** A person field: the person the value names, or none. */
export function PersonFieldEditor({
  field,
  value,
  people,
  onSet,
  invalid,
  disabled,
}: EditorProps<PersonId | null> & { people: ReadonlyMap<PersonId, Person_Serialize> }) {
  return (
    <PersonEditor
      className={GHOST_FIELD}
      disabled={disabled}
      invalid={invalid}
      label={field.name}
      onChange={(person) => void onSet(person)}
      people={people}
      value={value}
    />
  );
}

/**
 * A checkbox field. Unchecking stores `false`, which is a value; "Clear" removes the value, so
 * that an item with no value is told from one that holds `false`.
 */
export function CheckboxEditor({ field, value, onSet, invalid, disabled }: EditorProps<boolean | null>) {
  return (
    <div className="flex min-h-7 items-center gap-2">
      <Checkbox
        aria-invalid={invalid}
        aria-label={field.name}
        checked={value === true}
        disabled={disabled}
        onCheckedChange={(checked) => void onSet(checked)}
      />
      {value !== null ? (
        <Button disabled={disabled} onClick={() => void onSet(null)} size="xs" variant="ghost">
          Clear {field.name}
        </Button>
      ) : (
        <span className="text-muted-foreground text-ui">None</span>
      )}
    </div>
  );
}
