import { ListPlusIcon, PencilIcon, PlusIcon, RepeatIcon, Trash2Icon, Undo2Icon } from "lucide-react";
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { MenuItem, MenuSeparator } from "@/components/ui/menu";
import { DuplicateBadge, MarkersError, useDuplicateMarkers } from "@/features/markers/workspace-markers";
import { SettingsPage } from "@/features/settings/layout/settings-page";
import { SettingsRow } from "@/features/settings/layout/settings-row";
import { SettingsSection } from "@/features/settings/layout/settings-section";
import { refusalOf } from "@/features/settings/workflows/workflow-data";
import { HeaderActions } from "@/features/shell/header-bar";
import { Delayed, EmptyState, ErrorState } from "@/features/shell/states";
import type { FieldDef_Serialize } from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";
import { useCoreCommand } from "@/lib/use-core";
import { ChangeTypeDialog } from "./change-type-dialog";
import { CreateFieldDialog } from "./create-field-dialog";
import { useFieldData } from "./field-data";
import { DeleteFieldDialog } from "./field-page";
import { RenameFieldDialog } from "./rename-field-dialog";
import { FieldFacts, RowsSkeleton } from "@/features/settings/settings-parts";

/** A deleted field with the button that restores it; the core's refusal is shown under its name. */
function DeletedRow({ field }: { field: FieldDef_Serialize }) {
  const command = useCoreCommand();
  const readOnly = useReadOnly();
  const [error, setError] = useState<string | null>(null);

  async function restore() {
    setError(null);
    try {
      await command.mutateAsync({ type: "restore_field", field: field.id });
    } catch (failure) {
      setError(refusalOf(failure));
    }
  }

  return (
    <SettingsRow
      control={
        <Button
          aria-label={`Restore ${field.name}`}
          disabled={command.isPending || readOnly}
          onClick={() => void restore()}
          size="sm"
          variant="outline"
        >
          <Undo2Icon />
          Restore
        </Button>
      }
      description={
        <>
          <FieldFacts field={field} />
          {error ? (
            <span className="mt-0.5 block text-destructive-foreground" role="alert">
              {error}
            </span>
          ) : null}
        </>
      }
      name={field.name}
    />
  );
}

type Action = { type: "rename" | "type" | "delete"; field: FieldDef_Serialize };

/**
 * The custom fields of the workspace, and in their own section the deleted ones. A field marked
 * as a duplicate name shows the badge and a "Rename…" button that opens the rename dialog; every
 * field has the same dialogs in its "…" menu as its own page.
 */
export function FieldList() {
  const data = useFieldData();
  const duplicates = useDuplicateMarkers();
  const readOnly = useReadOnly();
  const [creating, setCreating] = useState(false);
  const [action, setAction] = useState<Action | null>(null);

  let body;
  if (data.isPending) {
    body = (
      <Delayed>
        <RowsSkeleton label="Loading fields" />
      </Delayed>
    );
  } else if (data.error) {
    body = (
      <ErrorState error={data.error} onRetry={data.refetch} title="The fields could not be loaded" />
    );
  } else {
    body = (
      <>
        {data.live.length === 0 ? (
          <EmptyState
            action={
              <Button disabled={readOnly} onClick={() => setCreating(true)} size="sm" variant="outline">
                <PlusIcon />
                Create a field
              </Button>
            }
            description="Custom fields add your own information to the items of a project."
            icon={ListPlusIcon}
            size="compact"
            title="No custom fields yet"
          />
        ) : (
          <SettingsSection
            description="Each project chooses which of these fields its items have."
            title="Fields"
          >
            {data.live.map((field) => (
              <SettingsRow
                control={
                  duplicates.fields.has(field.id) ? (
                    <>
                      <DuplicateBadge kind="name" />
                      <Button
                        disabled={readOnly}
                        onClick={() => setAction({ type: "rename", field })}
                        size="xs"
                        variant="outline"
                      >
                        Rename…
                      </Button>
                    </>
                  ) : null
                }
                description={<FieldFacts field={field} options />}
                key={field.id}
                menu={
                  <>
                    <MenuItem disabled={readOnly} onClick={() => setAction({ type: "rename", field })}>
                      <PencilIcon />
                      Rename…
                    </MenuItem>
                    <MenuItem disabled={readOnly} onClick={() => setAction({ type: "type", field })}>
                      <RepeatIcon />
                      Change type…
                    </MenuItem>
                    <MenuSeparator />
                    <MenuItem
                      disabled={readOnly}
                      onClick={() => setAction({ type: "delete", field })}
                      variant="destructive"
                    >
                      <Trash2Icon />
                      Delete field
                    </MenuItem>
                  </>
                }
                menuDisabled={readOnly}
                name={field.name}
                params={{ fieldId: field.id }}
                to="/settings/fields/$fieldId"
              />
            ))}
          </SettingsSection>
        )}
        {data.deleted.length > 0 ? (
          <SettingsSection description="Restore a field to use it again." title="Deleted fields">
            {data.deleted.map((field) => (
              <DeletedRow field={field} key={field.id} />
            ))}
          </SettingsSection>
        ) : null}
      </>
    );
  }

  return (
    <>
      <HeaderActions>
        <Button disabled={readOnly} onClick={() => setCreating(true)} size="sm">
          <PlusIcon />
          New field
        </Button>
      </HeaderActions>
      <SettingsPage
        description="Your own information on the items of a project."
        title="Custom fields"
      >
        {duplicates.error ? (
          <MarkersError error={duplicates.error} onRetry={duplicates.retry} />
        ) : null}
        {body}
      </SettingsPage>
      <CreateFieldDialog onOpenChange={setCreating} open={creating} />
      {action?.type === "rename" ? (
        <RenameFieldDialog field={action.field} onClose={() => setAction(null)} />
      ) : null}
      {action?.type === "type" ? (
        <ChangeTypeDialog field={action.field} onClose={() => setAction(null)} />
      ) : null}
      {action?.type === "delete" ? (
        <DeleteFieldDialog field={action.field} onClose={() => setAction(null)} />
      ) : null}
    </>
  );
}
