import {
  Combobox,
  ComboboxChip,
  ComboboxChips,
  ComboboxChipsInput,
  ComboboxEmpty,
  ComboboxInput,
  ComboboxItem,
  ComboboxList,
  ComboboxPopup,
  ComboboxValue,
} from "@/components/ui/combobox";
import { DELETED_PERSON } from "@/features/items/assignees";
import type { PersonId, Person_Serialize } from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";

/** The name of a person, or "deleted person" for one that is deleted or unknown. */
export function personName(person: Person_Serialize | undefined): string {
  return person && !person.tombstone ? person.display_name : DELETED_PERSON;
}

/**
 * The people an item is assigned to. `people` are all the workspace's people, deleted ones
 * included: only live ones can be added, and an assigned person who was deleted is shown as one
 * and can still be removed. `startOpen` opens the list with the input focused, for an editor that
 * is itself shown on request (a list cell's popover). It is disabled in a read-only workspace.
 */
export function AssigneesEditor({
  value,
  people,
  onChange,
  startOpen = false,
}: {
  value: readonly PersonId[];
  people: ReadonlyMap<PersonId, Person_Serialize>;
  onChange: (persons: PersonId[]) => void;
  startOpen?: boolean;
}) {
  const readOnly = useReadOnly();
  const options = [...people.values()].filter((person) => !person.tombstone).map((person) => person.id);
  return (
    <Combobox
      defaultOpen={startOpen && !readOnly}
      disabled={readOnly}
      items={options}
      itemToStringLabel={(id: PersonId) => personName(people.get(id))}
      multiple
      onValueChange={(next: PersonId[]) => onChange(next)}
      value={[...value]}
    >
      <ComboboxChips>
        <ComboboxValue>
          {(selected: PersonId[]) => (
            <>
              {selected.map((id) => (
                <ComboboxChip
                  key={id}
                  removeProps={{ "aria-label": `Remove ${personName(people.get(id))}` }}
                >
                  {personName(people.get(id))}
                </ComboboxChip>
              ))}
              <ComboboxChipsInput
                aria-label="Add assignee"
                autoFocus={startOpen}
                placeholder={selected.length > 0 ? undefined : "No assignees"}
              />
            </>
          )}
        </ComboboxValue>
      </ComboboxChips>
      <ComboboxPopup>
        <ComboboxEmpty>No people found.</ComboboxEmpty>
        <ComboboxList>
          {(id: PersonId) => (
            <ComboboxItem key={id} value={id}>
              {personName(people.get(id))}
            </ComboboxItem>
          )}
        </ComboboxList>
      </ComboboxPopup>
    </Combobox>
  );
}

/**
 * One person, for a field that holds a single one. The clear button removes the person (`null`);
 * a person who was deleted since is shown as one, cannot be chosen again and can be cleared.
 */
export function PersonEditor({
  label,
  value,
  people,
  onChange,
  invalid = false,
  disabled = false,
  className,
}: {
  label: string;
  value: PersonId | null;
  people: ReadonlyMap<PersonId, Person_Serialize>;
  onChange: (person: PersonId | null) => void;
  invalid?: boolean;
  disabled?: boolean;
  /** For the input's box, which a caller can give another look. */
  className?: string;
}) {
  const options = [...people.values()].filter((person) => !person.tombstone).map((person) => person.id);
  if (value !== null && !options.includes(value)) options.push(value);
  const isDeleted = (id: PersonId) => {
    const person = people.get(id);
    return !person || person.tombstone !== null;
  };
  return (
    <Combobox
      disabled={disabled}
      items={options}
      itemToStringLabel={(id: PersonId) => personName(people.get(id))}
      onValueChange={(next: PersonId | null) => onChange(next)}
      value={value}
    >
      <ComboboxInput
        aria-invalid={invalid}
        aria-label={label}
        className={className}
        clearProps={{ "aria-label": `Clear ${label}` }}
        placeholder="None"
        showClear={value !== null}
        showTrigger={value === null}
      />
      <ComboboxPopup>
        <ComboboxEmpty>No people found.</ComboboxEmpty>
        <ComboboxList>
          {(id: PersonId) => (
            <ComboboxItem disabled={isDeleted(id)} key={id} value={id}>
              {personName(people.get(id))}
            </ComboboxItem>
          )}
        </ComboboxList>
      </ComboboxPopup>
    </Combobox>
  );
}
