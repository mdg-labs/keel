import { Link, useNavigate } from "@tanstack/react-router";
import { ArrowLeftIcon, PencilIcon, RepeatIcon, Trash2Icon } from "lucide-react";
import { useState } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from "@/components/ui/empty";
import { Skeleton } from "@/components/ui/skeleton";
import { Switch } from "@/components/ui/switch";
import { DuplicateBadge, MarkersError, useDuplicateMarkers } from "@/features/markers/workspace-markers";
import { ErrorState } from "@/features/shell/states";
import { refusalOf } from "@/features/settings/workflows/workflow-data";
import type { FieldDef_Serialize, FieldId } from "@/lib/bindings.gen";
import { useCoreCommand } from "@/lib/use-core";
import { ChangeTypeDialog } from "./change-type-dialog";
import { DeleteDialog } from "./delete-dialog";
import { hasOptions, typeLabel, useFieldData } from "./field-data";
import { OptionsEditor } from "./options-editor";
import { RenameFieldDialog } from "./rename-field-dialog";

function BackLink() {
  return (
    <Button render={<Link to="/settings/fields" />} size="sm" variant="ghost">
      <ArrowLeftIcon />
      Custom fields
    </Button>
  );
}

/** The switch that makes a field required or optional; the core's refusal is shown under it. */
function RequiredToggle({ field }: { field: FieldDef_Serialize }) {
  const command = useCoreCommand();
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
    <div className="flex flex-col gap-1">
      <div className="flex items-center gap-3">
        <Switch
          aria-label="Required"
          checked={field.required}
          disabled={command.isPending}
          onCheckedChange={(next) => void change(next)}
        />
        <span className="font-medium text-sm">Required</span>
      </div>
      <p className="text-muted-foreground text-xs">
        Items need a value for a required field. Existing items without a value are not changed;
        they show as incomplete.
      </p>
      {error ? (
        <p className="text-destructive-foreground text-xs" role="alert">
          {error}
        </p>
      ) : null}
    </div>
  );
}

/**
 * The page of one live field: its name and type, the required switch, the options of a select
 * field, the change of its type and the deletion. A deleted field has no page; it is restored from the list.
 */
export function FieldPage({ fieldId }: { fieldId: FieldId }) {
  const data = useFieldData();
  const duplicates = useDuplicateMarkers();
  const navigate = useNavigate();
  const [dialog, setDialog] = useState<"rename" | "type" | "delete" | null>(null);

  if (data.isPending) {
    return (
      <div aria-label="Loading the field" className="flex flex-col gap-3" role="status">
        <Skeleton className="h-8 w-64" />
        <Skeleton className="h-10 w-full" />
        <Skeleton className="h-10 w-full" />
      </div>
    );
  }
  if (data.error) {
    return (
      <ErrorState
        error={data.error}
        onRetry={data.refetch}
        title="The field could not be loaded"
      />
    );
  }
  const field = data.live.find((candidate) => candidate.id === fieldId);
  if (!field) {
    return (
      <Empty>
        <EmptyHeader>
          <EmptyTitle>Field not found</EmptyTitle>
          <EmptyDescription>This workspace has no such field.</EmptyDescription>
        </EmptyHeader>
        <BackLink />
      </Empty>
    );
  }

  return (
    <section className="flex flex-col gap-4">
      <div>
        <BackLink />
      </div>
      <div className="flex items-center justify-between gap-3">
        <div className="flex items-center gap-3">
          <h1 className="font-heading font-semibold text-xl">{field.name}</h1>
          <Badge variant="outline">{typeLabel(field.field_type)}</Badge>
          {duplicates.fields.has(field.id) ? <DuplicateBadge kind="name" /> : null}
        </div>
        <div className="flex items-center gap-2">
          <Button onClick={() => setDialog("rename")} size="sm" variant="outline">
            <PencilIcon />
            Rename field
          </Button>
          <Button onClick={() => setDialog("type")} size="sm" variant="outline">
            <RepeatIcon />
            Change type…
          </Button>
          <Button onClick={() => setDialog("delete")} size="sm" variant="outline">
            <Trash2Icon />
            Delete field
          </Button>
        </div>
      </div>
      {duplicates.error ? (
        <MarkersError error={duplicates.error} onRetry={duplicates.retry} />
      ) : null}
      <RequiredToggle field={field} />
      {hasOptions(field.field_type) ? (
        <div className="flex flex-col gap-3">
          <h2 className="font-medium text-base">Options</h2>
          <OptionsEditor field={field} />
        </div>
      ) : null}
      {dialog === "rename" ? (
        <RenameFieldDialog field={field} onClose={() => setDialog(null)} />
      ) : null}
      {dialog === "type" ? (
        <ChangeTypeDialog field={field} onClose={() => setDialog(null)} />
      ) : null}
      {dialog === "delete" ? (
        <DeleteDialog
          command={{ type: "delete_field", field: field.id }}
          confirmLabel="Delete field"
          description="Projects stop offering the field and items keep their values. The field moves to the deleted fields, and restoring it brings back everything it held."
          onClose={() => setDialog(null)}
          onDone={() => void navigate({ to: "/settings/fields" })}
          title={`Delete field "${field.name}"?`}
        />
      ) : null}
    </section>
  );
}
