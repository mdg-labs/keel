import { PencilIcon, PlusIcon, Trash2Icon, UsersIcon, Undo2Icon } from "lucide-react";
import { useState } from "react";
import { Avatar } from "@/components/marks";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { MenuItem, MenuSeparator } from "@/components/ui/menu";
import { DeleteDialog } from "@/features/settings/fields/delete-dialog";
import { RowsSkeleton } from "@/features/settings/settings-parts";
import { SettingsPage } from "@/features/settings/layout/settings-page";
import { SettingsRow } from "@/features/settings/layout/settings-row";
import { SettingsSection } from "@/features/settings/layout/settings-section";
import { refusalOf } from "@/features/settings/workflows/workflow-data";
import { HeaderActions } from "@/features/shell/header-bar";
import { Delayed, EmptyState, ErrorState } from "@/features/shell/states";
import type { Person_Serialize } from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";
import { useCoreCommand } from "@/lib/use-core";
import { PersonDialog } from "./person-dialog";
import { kindLabel, SYSTEM_PERSON, usePeople } from "./use-people";

/** The Small muted line of a person: their email, else what kind of person they are. */
function detailOf(person: Person_Serialize): string {
  if (person.id === SYSTEM_PERSON) return "System";
  return person.email ? person.email : kindLabel(person.kind);
}

/** A deleted person with the button that restores it; the core's refusal is shown under the name. */
function DeletedRow({ person }: { person: Person_Serialize }) {
  const command = useCoreCommand();
  const readOnly = useReadOnly();
  const [error, setError] = useState<string | null>(null);

  async function restore() {
    setError(null);
    try {
      await command.mutateAsync({ type: "restore_person", id: person.id });
    } catch (failure) {
      setError(refusalOf(failure));
    }
  }

  return (
    <SettingsRow
      control={
        <Button
          aria-label={`Restore ${person.display_name}`}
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
          {detailOf(person)}
          {error ? (
            <span className="mt-0.5 block text-destructive-foreground" role="alert">
              {error}
            </span>
          ) : null}
        </>
      }
      leading={<Avatar person={{ id: person.id, name: person.display_name }} />}
      name={person.display_name}
    />
  );
}

/** The people of the workspace, and in their own section the deleted ones. */
export function PeopleList() {
  const data = usePeople();
  const readOnly = useReadOnly();
  const [dialog, setDialog] = useState<
    { type: "add" } | { type: "edit" | "delete"; person: Person_Serialize } | null
  >(null);

  // Nobody but the app's own person (or nobody): the page invites adding a person.
  const alone = data.live.every((person) => person.id === data.self);

  let body;
  if (data.isPending) {
    body = (
      <Delayed>
        <RowsSkeleton label="Loading people" />
      </Delayed>
    );
  } else if (data.error) {
    body = (
      <ErrorState error={data.error} onRetry={data.refetch} title="The people could not be loaded" />
    );
  } else {
    body = (
      <>
        {data.live.length > 0 ? (
          <SettingsSection description="Everyone that items can be assigned to." title="People">
            {data.live.map((person) => {
              const system = person.id === SYSTEM_PERSON;
              const badge =
                person.id === data.self ? (
                  <Badge variant="secondary">you</Badge>
                ) : person.kind === "agent" ? (
                  <Badge variant="outline">agent</Badge>
                ) : null;
              return (
                <SettingsRow
                  control={badge}
                  description={detailOf(person)}
                  key={person.id}
                  leading={<Avatar person={{ id: person.id, name: person.display_name }} />}
                  menu={
                    system ? undefined : (
                      <>
                        <MenuItem disabled={readOnly} onClick={() => setDialog({ type: "edit", person })}>
                          <PencilIcon />
                          Edit…
                        </MenuItem>
                        <MenuSeparator />
                        <MenuItem
                          disabled={readOnly}
                          onClick={() => setDialog({ type: "delete", person })}
                          variant="destructive"
                        >
                          <Trash2Icon />
                          Delete person
                        </MenuItem>
                      </>
                    )
                  }
                  menuDisabled={readOnly}
                  name={person.display_name}
                />
              );
            })}
          </SettingsSection>
        ) : null}
        {alone ? (
          <EmptyState
            action={
              <Button disabled={readOnly} onClick={() => setDialog({ type: "add" })} size="sm">
                <PlusIcon />
                Add person
              </Button>
            }
            description="Add the people who work on the items of this workspace."
            icon={UsersIcon}
            size="compact"
            title="No one else yet"
          />
        ) : null}
        {data.deleted.length > 0 ? (
          <SettingsSection description="Restore a person to assign them again." title="Deleted people">
            {data.deleted.map((person) => (
              <DeletedRow key={person.id} person={person} />
            ))}
          </SettingsSection>
        ) : null}
      </>
    );
  }

  return (
    <>
      {data.isPending || data.error || alone ? null : (
        <HeaderActions>
          <Button disabled={readOnly} onClick={() => setDialog({ type: "add" })} size="sm">
            <PlusIcon />
            Add person
          </Button>
        </HeaderActions>
      )}
      <SettingsPage description="Who works in this workspace, and who you are." title="People">
        {body}
      </SettingsPage>
      {dialog?.type === "add" ? <PersonDialog onClose={() => setDialog(null)} /> : null}
      {dialog?.type === "edit" ? (
        <PersonDialog onClose={() => setDialog(null)} person={dialog.person} />
      ) : null}
      {dialog?.type === "delete" ? (
        <DeleteDialog
          command={{ type: "delete_person", id: dialog.person.id }}
          confirmLabel="Delete person"
          description="Assignments to this person stay on their items and read as a deleted person, and you can restore the person from the deleted people."
          onClose={() => setDialog(null)}
          title={`Delete ${dialog.person.display_name}?`}
        />
      ) : null}
    </>
  );
}
