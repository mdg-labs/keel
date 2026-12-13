import { Link } from "@tanstack/react-router";
import { useState } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyTitle } from "@/components/ui/empty";
import { Skeleton } from "@/components/ui/skeleton";
import { Switch } from "@/components/ui/switch";
import { typeLabel } from "@/features/settings/fields/field-data";
import { refusalOf } from "@/features/settings/workflows/workflow-data";
import { ErrorState } from "@/features/shell/states";
import type { FieldDef_Serialize, Node_Serialize } from "@/lib/bindings.gen";
import { useCoreCommand, useCoreQuery } from "@/lib/use-core";

/** One live field with the switch that enables it for the project; the refusal shows under it. */
function FieldSwitch({
  field,
  project,
  enabled,
}: {
  field: FieldDef_Serialize;
  project: Node_Serialize;
  enabled: boolean;
}) {
  const command = useCoreCommand();
  const [error, setError] = useState<string | null>(null);

  async function change(next: boolean) {
    setError(null);
    try {
      await command.mutateAsync({
        type: next ? "enable_field_for_project" : "disable_field_for_project",
        field: field.id,
        project: project.id,
      });
    } catch (failure) {
      setError(refusalOf(failure));
    }
  }

  return (
    <li className="flex flex-col gap-1 border-b px-3 py-2 last:border-b-0">
      <div className="flex items-center gap-3">
        <Switch
          aria-label={`Enable ${field.name}`}
          checked={enabled}
          disabled={command.isPending}
          onCheckedChange={(next) => void change(next)}
        />
        <span className="min-w-0 flex-1 truncate font-medium text-sm">{field.name}</span>
        <Badge variant="outline">{typeLabel(field.field_type)}</Badge>
        {field.required ? <Badge variant="outline">Required</Badge> : null}
      </div>
      {error ? (
        <p className="pl-1 text-destructive-foreground text-xs" role="alert">
          {error}
        </p>
      ) : null}
    </li>
  );
}

/**
 * The "Fields" section of a project's settings: every live field of the workspace with a switch
 * for whether the project's items have it. Deleted fields are not listed; they are restored in
 * the workspace's field settings.
 */
export function ProjectFields({ project }: { project: Node_Serialize }) {
  const fields = useCoreQuery({ type: "list_fields" }, "fields");
  const projects = useCoreQuery({ type: "list_projects" }, "projects");
  // The project is read again here: the page's copy of it does not change when a switch does.
  const current = projects.data?.find((candidate) => candidate.id === project.id) ?? project;

  let body;
  if (fields.isPending) {
    body = (
      <div aria-label="Loading the fields" className="flex flex-col gap-2" role="status">
        <Skeleton className="h-10 w-full" />
        <Skeleton className="h-10 w-full" />
      </div>
    );
  } else if (fields.error) {
    body = (
      <ErrorState
        error={fields.error}
        onRetry={() => void fields.refetch()}
        title="The fields could not be loaded"
      />
    );
  } else {
    const live = fields.data.filter((field) => !field.tombstone);
    body =
      live.length === 0 ? (
        <Empty>
          <EmptyHeader>
            <EmptyTitle>No custom fields yet</EmptyTitle>
            <EmptyDescription>Create a field first, then enable it for this project.</EmptyDescription>
          </EmptyHeader>
          <EmptyContent>
            <Button render={<Link to="/settings/fields" />} size="sm">
              Create a field
            </Button>
          </EmptyContent>
        </Empty>
      ) : (
        <ul className="rounded-lg border">
          {live.map((field) => (
            <FieldSwitch
              enabled={current.enabled_fields.includes(field.id)}
              field={field}
              key={field.id}
              project={current}
            />
          ))}
        </ul>
      );
  }

  return (
    <section aria-labelledby="project-fields" className="flex flex-col gap-3">
      <div className="flex flex-col gap-1">
        <h2 className="font-medium text-base" id="project-fields">
          Fields
        </h2>
        <p className="text-muted-foreground text-sm">
          A field is offered on the items of this project while it is enabled. Disabling a field
          keeps the values the items hold; they show again when it is enabled again.
        </p>
      </div>
      {body}
    </section>
  );
}
