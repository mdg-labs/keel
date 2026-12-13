import type { ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from "@/components/ui/empty";
import { Skeleton } from "@/components/ui/skeleton";
import { DateEditor } from "@/features/items/editors/date";
import { ErrorState } from "@/features/shell/states";
import type {
  FieldDef_Serialize,
  ItemDetail_Serialize,
  JsonValue,
  NodeId,
  PersonId,
  Person_Serialize,
} from "@/lib/bindings.gen";
import { useCoreQuery } from "@/lib/use-core";
import { useItemEdits } from "../use-item-edits";
import { type Held, readHeld } from "./field-value";
import { CheckboxEditor, PersonFieldEditor } from "./person-checkbox";
import { MultiSelectEditor, SingleSelectEditor } from "./select";
import { NumberEditor, TextEditor } from "./text-number";
import { UrlEditor } from "./url";

/** How the section opens what it links to. */
export type FieldsActions = {
  onOpenProjectSettings: (project: NodeId) => void;
};

function LoadingFields() {
  return (
    <div aria-label="Loading custom fields" className="flex flex-col gap-3" role="status">
      <Skeleton className="h-4 w-24" />
      <Skeleton className="h-9 w-full" />
      <Skeleton className="h-9 w-full" />
    </div>
  );
}

function Row({
  field,
  error,
  hint,
  children,
}: {
  field: FieldDef_Serialize;
  error?: string;
  hint?: string;
  children: ReactNode;
}) {
  return (
    <div className="grid grid-cols-[7rem_1fr] items-start gap-2" data-field={field.id}>
      <dt className="flex flex-col pt-2 text-muted-foreground text-sm">
        {field.name}
        {field.required ? <span className="text-xs">Required</span> : null}
      </dt>
      <dd className="flex min-w-0 flex-col gap-1">
        {children}
        {hint ? <p className="text-muted-foreground text-xs">{hint}</p> : null}
        {error ? (
          <p className="text-destructive-foreground text-xs" role="alert">
            {error}
          </p>
        ) : null}
      </dd>
    </div>
  );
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
}: {
  field: FieldDef_Serialize;
  held: Held;
  people: ReadonlyMap<PersonId, Person_Serialize>;
  onSet: (value: JsonValue | null) => Promise<boolean>;
  invalid: boolean;
}) {
  const props = { field, onSet, invalid };
  switch (field.field_type) {
    case "text":
      return <TextEditor {...props} value={valueOf(held, asString, "")} />;
    case "url":
      return <UrlEditor {...props} value={valueOf(held, asString, "")} />;
    case "number":
      return <NumberEditor {...props} value={valueOf<number | null>(held, asNumber, null)} />;
    case "date":
      return (
        <DateEditor
          label={field.name}
          onChange={(date) => void onSet(date)}
          value={valueOf<string | null>(held, asString, null)}
        />
      );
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
 * stays.
 */
export function ItemFields({
  detail,
  onOpenProjectSettings,
}: { detail: ItemDetail_Serialize } & FieldsActions) {
  const { node, project } = detail;
  const fields = useCoreQuery({ type: "list_fields", project, include_deleted: false }, "fields");
  const people = useCoreQuery({ type: "list_people", include_deleted: true }, "people");
  const { run, errors } = useItemEdits();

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
      <Empty>
        <EmptyHeader>
          <EmptyTitle>No custom fields enabled for this project</EmptyTitle>
          <EmptyDescription>Custom fields are enabled in the project's settings.</EmptyDescription>
        </EmptyHeader>
        <Button onClick={() => onOpenProjectSettings(project)} size="sm" variant="outline">
          Open project settings
        </Button>
      </Empty>
    );
  }

  const personById = new Map(people.data.map((person) => [person.id, person]));
  return (
    <div className="flex flex-col gap-3">
      <h3 className="font-medium text-sm">Fields</h3>
      <dl className="flex flex-col gap-3">
        {fields.data.map((field) => {
          const held = readHeld(field, node.field_values[field.id]);
          const key = `field:${field.id}` as const;
          return (
            <Row
              error={errors[key]}
              field={field}
              hint={held.kind === "unreadable" ? UNREADABLE_HINT : undefined}
              key={field.id}
            >
              <FieldEditor
                field={field}
                held={held}
                invalid={errors[key] !== undefined}
                onSet={(value) =>
                  run(key, { type: "set_field_value", item: node.id, field: field.id, value })
                }
                people={personById}
              />
            </Row>
          );
        })}
      </dl>
    </div>
  );
}

/** The `customFields` slot of the detail panel. */
export function customFieldsSlot(actions: FieldsActions): (detail: ItemDetail_Serialize) => ReactNode {
  return (detail) => <ItemFields detail={detail} {...actions} />;
}
