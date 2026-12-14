import { PencilIcon, PlusIcon, Trash2Icon, Undo2Icon } from "lucide-react";
import { useState } from "react";
import { Avatar, AvatarFallback } from "@/components/ui/avatar";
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
import { DeleteDialog } from "@/features/settings/fields/delete-dialog";
import { refusalOf } from "@/features/settings/workflows/workflow-data";
import { ErrorState } from "@/features/shell/states";
import type { Person_Serialize } from "@/lib/bindings.gen";
import { useCoreCommand } from "@/lib/use-core";
import { PersonDialog } from "./person-dialog";
import { kindLabel, SYSTEM_PERSON, usePeople } from "./use-people";

function initialsOf(name: string): string {
  const letters = name
    .split(/\s+/)
    .filter((word) => word !== "")
    .map((word) => [...word][0]);
  return (letters.length > 1 ? letters[0] + letters[letters.length - 1] : letters[0] ?? "?").toUpperCase();
}

function Who({ person, isSelf }: { person: Person_Serialize; isSelf: boolean }) {
  return (
    <div className="flex items-center gap-2">
      <Avatar className="[--avatar-size:--spacing(6)]">
        <AvatarFallback>{initialsOf(person.display_name)}</AvatarFallback>
      </Avatar>
      <span className="font-medium">{person.display_name}</span>
      {isSelf ? <Badge variant="secondary">you</Badge> : null}
    </div>
  );
}

/** A deleted person with the button that restores it; the core's refusal is shown under the row. */
function DeletedRow({ person }: { person: Person_Serialize }) {
  const command = useCoreCommand();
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
    <li className="flex flex-col gap-1 border-b px-3 py-2 last:border-b-0">
      <div className="flex items-center gap-3">
        <span className="min-w-0 flex-1 truncate font-medium text-sm">{person.display_name}</span>
        <span className="text-muted-foreground text-sm">{person.email}</span>
        <Badge variant="outline">{kindLabel(person.kind)}</Badge>
        <Button
          aria-label={`Restore ${person.display_name}`}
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

/** The people of the workspace, and in their own section the deleted ones. */
export function PeopleList() {
  const data = usePeople();
  const [dialog, setDialog] = useState<
    { type: "add" } | { type: "edit" | "delete"; person: Person_Serialize } | null
  >(null);

  // Nobody but the app's own person (or nobody): the page invites adding a person.
  const alone = data.live.every((person) => person.id === data.self);

  let body;
  if (data.isPending) {
    body = (
      <div aria-label="Loading people" className="flex flex-col gap-2" role="status">
        <Skeleton className="h-10 w-full" />
        <Skeleton className="h-10 w-full" />
        <Skeleton className="h-10 w-full" />
      </div>
    );
  } else if (data.error) {
    body = (
      <ErrorState error={data.error} onRetry={data.refetch} title="The people could not be loaded" />
    );
  } else {
    body = (
      <>
        {data.live.length > 0 ? (
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Name</TableHead>
                <TableHead>Email</TableHead>
                <TableHead>Kind</TableHead>
                <TableHead className="w-0">
                  <span className="sr-only">Actions</span>
                </TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {data.live.map((person) => {
                const system = person.id === SYSTEM_PERSON;
                return (
                  <TableRow key={person.id}>
                    <TableCell>
                      <Who isSelf={person.id === data.self} person={person} />
                    </TableCell>
                    <TableCell className="text-muted-foreground">{person.email}</TableCell>
                    <TableCell className="text-muted-foreground">
                      {system ? "System" : kindLabel(person.kind)}
                    </TableCell>
                    <TableCell>
                      {system ? null : (
                        <div className="flex items-center gap-1">
                          <Button
                            aria-label={`Edit ${person.display_name}`}
                            onClick={() => setDialog({ type: "edit", person })}
                            size="icon"
                            variant="ghost"
                          >
                            <PencilIcon />
                          </Button>
                          <Button
                            aria-label={`Delete ${person.display_name}`}
                            onClick={() => setDialog({ type: "delete", person })}
                            size="icon"
                            variant="ghost"
                          >
                            <Trash2Icon />
                          </Button>
                        </div>
                      )}
                    </TableCell>
                  </TableRow>
                );
              })}
            </TableBody>
          </Table>
        ) : null}
        {alone ? (
          <Empty>
            <EmptyHeader>
              <EmptyTitle>No one else yet</EmptyTitle>
              <EmptyDescription>Add the people who work on the items of this workspace.</EmptyDescription>
            </EmptyHeader>
            <EmptyContent>
              <Button onClick={() => setDialog({ type: "add" })} size="sm">
                <PlusIcon />
                Add person
              </Button>
            </EmptyContent>
          </Empty>
        ) : null}
        {data.deleted.length > 0 ? (
          <section aria-labelledby="deleted-people" className="flex flex-col gap-2">
            <h2 className="font-medium text-base" id="deleted-people">
              Deleted people
            </h2>
            <ul className="rounded-lg border">
              {data.deleted.map((person) => (
                <DeletedRow key={person.id} person={person} />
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
        <h1 className="font-heading font-semibold text-xl">People</h1>
        {data.isPending || data.error || alone ? null : (
          <Button onClick={() => setDialog({ type: "add" })} size="sm">
            <PlusIcon />
            Add person
          </Button>
        )}
      </div>
      {body}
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
    </section>
  );
}
