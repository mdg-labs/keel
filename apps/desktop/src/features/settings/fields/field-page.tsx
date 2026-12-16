import { Link, useNavigate } from "@tanstack/react-router";
import { ListPlusIcon } from "lucide-react";
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import { DuplicateBadge, MarkersError, useDuplicateMarkers } from "@/features/markers/workspace-markers";
import { SettingsPage } from "@/features/settings/layout/settings-page";
import { SettingsRow } from "@/features/settings/layout/settings-row";
import { SettingsSection } from "@/features/settings/layout/settings-section";
import { refusalOf } from "@/features/settings/workflows/workflow-data";
import { PageHeader } from "@/features/shell/header-bar";
import { Delayed, EmptyState, ErrorState } from "@/features/shell/states";
import type { FieldDef_Serialize, FieldId } from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";
import { useCoreCommand } from "@/lib/use-core";
import { ChangeTypeDialog } from "./change-type-dialog";
import { DeleteDialog } from "./delete-dialog";
import { hasOptions, typeLabel, useFieldData } from "./field-data";
import { OptionsEditor } from "./options-editor";
import { RenameFieldDialog } from "./rename-field-dialog";
import { RowsSkeleton } from "@/features/settings/settings-parts";

/** The confirmation that deletes a field; `onDone` runs once the core has deleted it. */
export function DeleteFieldDialog({
  field,
  onClose,
  onDone,
}: {
  field: FieldDef_Serialize;
  onClose: () => void;
  onDone?: () => void;
}) {
  return (
    <DeleteDialog
      command={{ type: "delete_field", field: field.id }}
      confirmLabel="Delete field"
      description="Projects stop offering the field and items keep their values, and you can restore the field from the deleted fields."
      onClose={onClose}
      onDone={onDone}
      title={`Delete field "${field.name}"?`}
    />
  );
}

/** The row with the switch that makes a field required or optional; a refusal shows under its note. */
function RequiredRow({ field }: { field: FieldDef_Serialize }) {
  const command = useCoreCommand();
  const readOnly = useReadOnly();
  const [error, setError] = useState<string | null>(null);

  async function change(required: boolean) {
    setError(null);
    try {
      await command.mutateAsync({ type: "set_field_required", field: field.id, required });
    } catch (failure) {
      setError(refusalOf(failure));
    }
  }

  return (
    <SettingsRow
      control={
        <Switch
          aria-label="Required"
          checked={field.required}
          disabled={command.isPending || readOnly}
          onCheckedChange={(next) => void change(next)}
        />
      }
      description={
        <>
          Items need a value for a required field. Existing items without a value are not changed;
          they show as incomplete.
          {error ? (
            <span className="mt-0.5 block text-destructive-foreground" role="alert">
              {error}
            </span>
          ) : null}
        </>
      }
      name="Required"
    />
  );
}

/**
 * The page of one live field: its name, type and required switch, the options of a select field,
 * the change of its type and the deletion. A deleted field has no page; it is restored from the
 * list. The page names itself in the header bar, with the field's name once it is read.
 */
export function FieldPage({ fieldId }: { fieldId: FieldId }) {
  const data = useFieldData();
  const duplicates = useDuplicateMarkers();
  const navigate = useNavigate();
  const readOnly = useReadOnly();
  const [dialog, setDialog] = useState<"rename" | "type" | "delete" | null>(null);

  if (data.isPending) {
    return (
      <>
        <PageHeader name="Custom fields" parent={{ name: "Settings", to: "/settings" }} />
        <Delayed>
          <RowsSkeleton label="Loading the field" />
        </Delayed>
      </>
    );
  }
  if (data.error) {
    return (
      <>
        <PageHeader name="Custom fields" parent={{ name: "Settings", to: "/settings" }} />
        <ErrorState
          error={data.error}
          onRetry={data.refetch}
          title="The field could not be loaded"
        />
      </>
    );
  }
  const field = data.live.find((candidate) => candidate.id === fieldId);
  if (!field) {
    return (
      <>
        <PageHeader name="Custom fields" parent={{ name: "Settings", to: "/settings" }} />
        <EmptyState
          action={
            <Button render={<Link to="/settings/fields" />} size="sm" variant="outline">
              Custom fields
            </Button>
          }
          description="This workspace has no such field."
          icon={ListPlusIcon}
          title="Field not found"
        />
      </>
    );
  }

  return (
    <>
      <PageHeader name={field.name} parent={{ name: "Settings", to: "/settings" }} />
      <SettingsPage
        description="Its name and type, whether items need a value, and its options."
        title={field.name}
      >
        {duplicates.error ? (
          <MarkersError error={duplicates.error} onRetry={duplicates.retry} />
        ) : null}
        <SettingsSection title="Field">
          <SettingsRow
            control={
              <>
                {duplicates.fields.has(field.id) ? <DuplicateBadge kind="name" /> : null}
                <Button
                  disabled={readOnly}
                  onClick={() => setDialog("rename")}
                  size="sm"
                  variant="outline"
                >
                  Rename field
                </Button>
              </>
            }
            description="What projects and items call this field."
            name="Name"
          />
          <SettingsRow
            control={
              <Button disabled={readOnly} onClick={() => setDialog("type")} size="sm" variant="outline">
                Change type…
              </Button>
            }
            description={typeLabel(field.field_type)}
            name="Type"
          />
          <RequiredRow field={field} />
          <SettingsRow
            control={
              <Button
                disabled={readOnly}
                onClick={() => setDialog("delete")}
                size="sm"
                variant="destructive-outline"
              >
                Delete field
              </Button>
            }
            description="Projects stop offering the field. Items keep their values."
            name="Delete"
          />
        </SettingsSection>
        {hasOptions(field.field_type) ? <OptionsEditor field={field} /> : null}
      </SettingsPage>
      {dialog === "rename" ? (
        <RenameFieldDialog field={field} onClose={() => setDialog(null)} />
      ) : null}
      {dialog === "type" ? (
        <ChangeTypeDialog field={field} onClose={() => setDialog(null)} />
      ) : null}
      {dialog === "delete" ? (
        <DeleteFieldDialog
          field={field}
          onClose={() => setDialog(null)}
          onDone={() => void navigate({ to: "/settings/fields" })}
        />
      ) : null}
    </>
  );
}
