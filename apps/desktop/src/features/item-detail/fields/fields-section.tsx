import { createContext, type ReactNode, useContext } from "react";
import { Button } from "@/components/ui/button";
import { DateEditor, formatLocalDate } from "@/features/items/editors/date";
import { ErrorState } from "@/features/shell/states";
import type {
  FieldDef_Serialize,
  ItemDetail_Serialize,
  JsonValue,
  NodeId,
  PersonId,
  Person_Serialize,
} from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";
import { useCoreQuery } from "@/lib/use-core";
import { NoValue, PropertyList, PropertyRow, PropertyRowSkeleton, ValueButton } from "../property-row";
import { useItemEdits } from "../use-item-edits";
import { type Held, heldOf, valueName } from "./field-value";
import { CheckboxEditor, PersonFieldEditor } from "./person-checkbox";
import { MultiSelectEditor, SingleSelectEditor } from "./select";
import { NumberEditor, TextEditor } from "./text-number";
import { UrlEditor } from "./url";

/** How the section opens what it links to. */
export type FieldsActions = {
  onOpenProjectSettings: (project: NodeId) => void;
};

/**
 * Whether the rows carry `data-field`, by which the alert of a missing required field finds the
 * row to fill in. The page of an item turns it off while a panel is open over it, so that the
 * alert of the panel finds the panel's own row.
 */
export const FieldAnchors = createContext(true);

function LoadingFields() {
  return (
    <div aria-label="Loading custom fields" role="status">
      <PropertyList>
        <PropertyRowSkeleton />
        <PropertyRowSkeleton />
      </PropertyList>
    </div>
  );
}

/** The text an edit of a field that is typed into sends; nothing for a field that is chosen from. */
function typedText(field: FieldDef_Serialize, value: JsonValue | null): string | undefined {
  const typed = ["text", "number", "url"].includes(field.field_type);
  return typed ? String(value ?? "") : undefined;
}

const UNREADABLE_HINT =
  "The stored value does not fit this field's type, so it is shown empty. Setting a new value replaces it.";

function valueOf<T>(held: Held, pick: (value: JsonValue) => T | undefined, none: T): T {
  return held.kind === "value" ? (pick(held.value) ?? none) : none;
}

const asString = (value: JsonValue) => (typeof value === "string" ? value : undefined);
const asNumber = (value: JsonValue) => (typeof value === "number" ? value : undefined);
const asBoolean = (value: JsonValue) => (typeof value === "boolean" ? value : undefined);
const asStrings = (value: JsonValue) =>
  Array.isArray(value) && value.every((entry) => typeof entry === "string")
    ? (value as string[])
    : undefined;

function FieldEditor({
  field,
  held,
  people,
  onSet,
  invalid,
  disabled,
}: {
  field: FieldDef_Serialize;
  held: Held;
  people: ReadonlyMap<PersonId, Person_Serialize>;
  onSet: (value: JsonValue | null) => Promise<boolean>;
  invalid: boolean;
  disabled: boolean;
}) {
  const props = { field, onSet, invalid, disabled };
  switch (field.field_type) {
    case "text":
      return <TextEditor {...props} value={valueOf(held, asString, "")} />;
    case "url":
      return <UrlEditor {...props} value={valueOf(held, asString, "")} />;
    case "number":
      return <NumberEditor {...props} value={valueOf<number | null>(held, asNumber, null)} />;
    case "date": {
      const date = valueOf<string | null>(held, asString, null);
      const shown = date === null ? null : formatLocalDate(date);
      return (
        <DateEditor
          label={field.name}
          onChange={(next) => void onSet(next)}
          trigger={
            <ValueButton
              aria-invalid={invalid}
              aria-label={valueName(field.name, shown)}
              className="aria-invalid:border-destructive/36"
              disabled={disabled}
            >
              {date === null ? <NoValue /> : <time dateTime={date}>{shown}</time>}
            </ValueButton>
          }
          value={date}
        />
      );
    }
    case "single_select":
      return <SingleSelectEditor {...props} value={valueOf<string | null>(held, asString, null)} />;
    case "multi_select":
      return <MultiSelectEditor {...props} value={valueOf<string[]>(held, asStrings, [])} />;
    case "person":
      return (
        <PersonFieldEditor
          {...props}
          people={people}
          value={valueOf<string | null>(held, asString, null)}
        />
      );
    case "checkbox":
      return <CheckboxEditor {...props} value={valueOf<boolean | null>(held, asBoolean, null)} />;
  }
}

/**
 * The custom fields enabled for the item's project, each with the editor of its type. An edit
 * sends `SetFieldValue`; a refusal of the core is shown at the editor and the value the item holds
 * stays. A stored value the core does not read for the field's type (`unreadable_fields` of the
 * item) is shown as empty with a hint.
 */
export function ItemFields({
  detail,
  onOpenProjectSettings,
}: { detail: ItemDetail_Serialize } & FieldsActions) {
  const { node, project } = detail;
  const fields = useCoreQuery({ type: "list_fields", project, include_deleted: false }, "fields");
  const people = useCoreQuery({ type: "list_people", include_deleted: true }, "people");
  const { run, errors } = useItemEdits();
  const readOnly = useReadOnly();
  const anchored = useContext(FieldAnchors);

  const failure = fields.error ?? people.error;
  if (failure) {
    return (
      <ErrorState
        error={failure}
        onRetry={() => {
          if (fields.isError) void fields.refetch();
          if (people.isError) void people.refetch();
        }}
        title="The custom fields could not be loaded"
      />
    );
  }
  if (!fields.data || !people.data) return <LoadingFields />;
  if (fields.data.length === 0) {
    return (
      <div className="flex flex-col items-start gap-1">
        <p className="font-medium text-ui">No custom fields enabled for this project</p>
        <p className="text-muted-foreground text-xs">
          Custom fields are enabled in the project's settings.
        </p>
        <Button onClick={() => onOpenProjectSettings(project)} size="xs" variant="outline">
          Open project settings
        </Button>
      </div>
    );
  }

  const personById = new Map(people.data.map((person) => [person.id, person]));
  const unreadable = new Set(detail.unreadable_fields);
  return (
    <PropertyList>
      {fields.data.map((field) => {
        const held = heldOf(node.field_values[field.id], unreadable.has(field.id));
        const key = `field:${field.id}` as const;
        return (
          <PropertyRow
            // An address needs the width: in a list of two columns its row takes both.
            className={field.field_type === "url" ? "@lg:col-span-2" : undefined}
            data-field={anchored ? field.id : undefined}
            error={errors[key]}
            hint={held.kind === "unreadable" ? UNREADABLE_HINT : undefined}
            key={field.id}
            label={field.name}
            note={field.required ? "Required" : undefined}
          >
            <FieldEditor
              disabled={readOnly}
              field={field}
              held={held}
              invalid={errors[key] !== undefined}
              onSet={(value) =>
                run(
                  key,
                  { type: "set_field_value", item: node.id, field: field.id, value },
                  { name: `field "${field.name}"`, typed: typedText(field, value) },
                )
              }
              people={personById}
            />
          </PropertyRow>
        );
      })}
    </PropertyList>
  );
}

/** The `customFields` slot of the detail panel. */
export function customFieldsSlot(actions: FieldsActions): (detail: ItemDetail_Serialize) => ReactNode {
  return (detail) => <ItemFields detail={detail} {...actions} />;
}
