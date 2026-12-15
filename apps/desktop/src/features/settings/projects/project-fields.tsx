import { Link } from "@tanstack/react-router";
import { ListPlusIcon } from "lucide-react";
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import { FieldFacts, RowsSkeleton } from "@/features/settings/settings-parts";
import { SettingsRow } from "@/features/settings/layout/settings-row";
import { SettingsSection } from "@/features/settings/layout/settings-section";
import { refusalOf } from "@/features/settings/workflows/workflow-data";
import { Delayed, EmptyState, ErrorState } from "@/features/shell/states";
import type { FieldDef_Serialize, Node_Serialize } from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";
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
  const readOnly = useReadOnly();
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
    <SettingsRow
      control={
        <Switch
          aria-label={`Enable ${field.name}`}
          checked={enabled}
          disabled={command.isPending || readOnly}
          onCheckedChange={(next) => void change(next)}
        />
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

/**
 * The "Custom fields" section of a project's settings: every live field of the workspace with a
 * switch for whether the project's items have it. Deleted fields are not listed; they are
 * restored in the workspace's field settings.
 */
export function ProjectFields({ project }: { project: Node_Serialize }) {
  const fields = useCoreQuery({ type: "list_fields" }, "fields");
  const projects = useCoreQuery({ type: "list_projects" }, "projects");
  // The project is read again here: the page's copy of it does not change when a switch does.
  const current = projects.data?.find((candidate) => candidate.id === project.id) ?? project;

  if (fields.isPending) {
    return (
      <Delayed>
        <RowsSkeleton label="Loading the fields" rows={2} />
      </Delayed>
    );
  }
  if (fields.error) {
    return (
      <ErrorState
        error={fields.error}
        onRetry={() => void fields.refetch()}
        title="The fields could not be loaded"
      />
    );
  }
  const live = fields.data.filter((field) => !field.tombstone);
  if (live.length === 0) {
    return (
      <EmptyState
        action={
          <Button render={<Link to="/settings/fields" />} size="sm">
            Create a field
          </Button>
        }
        description="Create a field first, then enable it for this project."
        icon={ListPlusIcon}
        size="compact"
        title="No custom fields yet"
      />
    );
  }
  return (
    <SettingsSection
      description="A field is offered on the items of this project while it is enabled. Disabling a field keeps the values the items hold; they show again when it is enabled again."
      title="Custom fields"
    >
      {live.map((field) => (
        <FieldSwitch
          enabled={current.enabled_fields.includes(field.id)}
          field={field}
          key={field.id}
          project={current}
        />
      ))}
    </SettingsSection>
  );
}
