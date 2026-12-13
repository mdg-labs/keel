import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { PersonEditor } from "@/features/items/editors/assignees";
import type { PersonId, Person_Serialize } from "@/lib/bindings.gen";
import type { EditorProps } from "./field-value";

/** A person field: the person the value names, or none. */
export function PersonFieldEditor({
  field,
  value,
  people,
  onSet,
  invalid,
}: EditorProps<PersonId | null> & { people: ReadonlyMap<PersonId, Person_Serialize> }) {
  return (
    <PersonEditor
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
export function CheckboxEditor({ field, value, onSet, invalid }: EditorProps<boolean | null>) {
  return (
    <div className="flex items-center gap-2">
      <Checkbox
        aria-invalid={invalid}
        aria-label={field.name}
        checked={value === true}
        onCheckedChange={(checked) => void onSet(checked)}
      />
      {value !== null ? (
        <Button onClick={() => void onSet(null)} size="xs" variant="ghost">
          Clear {field.name}
        </Button>
      ) : (
        <span className="text-muted-foreground text-sm">Not set</span>
      )}
    </div>
  );
}
