import { Link } from "@tanstack/react-router";
import { PlusIcon, Undo2Icon } from "lucide-react";
import { useState } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyTitle } from "@/components/ui/empty";
import { Skeleton } from "@/components/ui/skeleton";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { DuplicateBadge, MarkersError, useDuplicateMarkers } from "@/features/markers/workspace-markers";
import { ErrorState } from "@/features/shell/states";
import { refusalOf } from "@/features/settings/workflows/workflow-data";
import type { FieldDef_Serialize } from "@/lib/bindings.gen";
import { useCoreCommand } from "@/lib/use-core";
import { CreateFieldDialog } from "./create-field-dialog";
import { liveOptions, typeLabel, useFieldData } from "./field-data";
import { RenameFieldDialog } from "./rename-field-dialog";

/** A deleted field with the button that restores it; the core's refusal is shown under the row. */
function DeletedRow({ field }: { field: FieldDef_Serialize }) {
  const command = useCoreCommand();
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
    <li className="flex flex-col gap-1 border-b px-3 py-2 last:border-b-0">
      <div className="flex items-center gap-3">
        <span className="min-w-0 flex-1 truncate font-medium text-sm">{field.name}</span>
        <Badge variant="outline">{typeLabel(field.field_type)}</Badge>
        <Button
          aria-label={`Restore ${field.name}`}
          disabled={command.isPending}
          onClick={() => void restore()}
          size="sm"
          variant="outline"
        >
          <Undo2Icon />
          Restore
        </Button>
      </div>
      {error ? (
        <p className="text-destructive-foreground text-xs" role="alert">
          {error}
        </p>
      ) : null}
    </li>
  );
}

/**
 * The custom fields of the workspace, and in their own section the deleted ones. A field marked as
 * a duplicate name shows the badge and a "Rename…" button that opens the rename dialog of the
 * field page.
 */
export function FieldList() {
  const data = useFieldData();
  const duplicates = useDuplicateMarkers();
  const [creating, setCreating] = useState(false);
  const [renaming, setRenaming] = useState<FieldDef_Serialize | null>(null);

  let body;
  if (data.isPending) {
    body = (
      <div aria-label="Loading fields" className="flex flex-col gap-2" role="status">
        <Skeleton className="h-10 w-full" />
        <Skeleton className="h-10 w-full" />
        <Skeleton className="h-10 w-full" />
      </div>
    );
  } else if (data.error) {
    body = (
      <ErrorState error={data.error} onRetry={data.refetch} title="The fields could not be loaded" />
    );
  } else {
    body = (
      <>
        {data.live.length === 0 ? (
          <Empty>
            <EmptyHeader>
              <EmptyTitle>No custom fields yet</EmptyTitle>
              <EmptyDescription>
                Custom fields add your own information to the items of a project.
              </EmptyDescription>
            </EmptyHeader>
            <EmptyContent>
              <Button onClick={() => setCreating(true)} size="sm">
                <PlusIcon />
                Create a field
              </Button>
            </EmptyContent>
          </Empty>
        ) : (
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Field</TableHead>
                <TableHead>Type</TableHead>
                <TableHead>Required</TableHead>
                <TableHead>Options</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {data.live.map((field) => (
                <TableRow key={field.id}>
                  <TableCell>
                    <Link
                      className="font-medium underline-offset-4 hover:underline"
                      params={{ fieldId: field.id }}
                      to="/settings/fields/$fieldId"
                    >
                      {field.name}
                    </Link>
                    {duplicates.fields.has(field.id) ? (
                      <span className="ml-2 inline-flex items-center gap-2">
                        <DuplicateBadge kind="name" />
                        <Button onClick={() => setRenaming(field)} size="xs" variant="outline">
                          Rename…
                        </Button>
                      </span>
                    ) : null}
                  </TableCell>
                  <TableCell className="text-muted-foreground">
                    {typeLabel(field.field_type)}
                  </TableCell>
                  <TableCell>{field.required ? <Badge variant="outline">Required</Badge> : null}</TableCell>
                  <TableCell className="text-muted-foreground">
                    {liveOptions(field)
                      .map((option) => option.name)
                      .join(", ")}
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        )}
        {data.deleted.length > 0 ? (
          <section aria-labelledby="deleted-fields" className="flex flex-col gap-2">
            <h2 className="font-medium text-base" id="deleted-fields">
              Deleted fields
            </h2>
            <ul className="rounded-lg border">
              {data.deleted.map((field) => (
                <DeletedRow field={field} key={field.id} />
              ))}
            </ul>
          </section>
        ) : null}
      </>
    );
  }

  return (
    <section className="flex flex-col gap-4">
      <div className="flex items-center justify-between gap-3">
        <h1 className="font-heading font-semibold text-xl">Custom fields</h1>
        <Button onClick={() => setCreating(true)} size="sm">
          <PlusIcon />
          New field
        </Button>
      </div>
      {duplicates.error ? (
        <MarkersError error={duplicates.error} onRetry={duplicates.retry} />
      ) : null}
      {body}
      <CreateFieldDialog onOpenChange={setCreating} open={creating} />
      {renaming ? <RenameFieldDialog field={renaming} onClose={() => setRenaming(null)} /> : null}
    </section>
  );
}
