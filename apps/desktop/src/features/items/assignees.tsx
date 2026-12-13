import { Avatar, AvatarFallback, AvatarGroup } from "@/components/ui/avatar";
import type { PersonId, Person_Serialize } from "@/lib/bindings.gen";

export const DELETED_PERSON = "deleted person";

function nameOf(person: Person_Serialize | undefined): string {
  if (!person || person.tombstone) return DELETED_PERSON;
  return person.display_name;
}

function initialsOf(name: string): string {
  const words = name.split(/\s+/).filter(Boolean);
  return words
    .slice(0, 2)
    .map((word) => Array.from(word)[0]?.toUpperCase())
    .join("");
}

/** The people an item is assigned to, as avatars with their names; a deleted person is named as one. */
export function Assignees({
  ids,
  people,
}: {
  ids: readonly PersonId[];
  people: ReadonlyMap<PersonId, Person_Serialize>;
}) {
  if (ids.length === 0) return <span className="text-muted-foreground">&mdash;</span>;
  return (
    <AvatarGroup className="[--avatar-size:--spacing(6)]">
      {ids.map((id) => {
        const person = people.get(id);
        const name = nameOf(person);
        return (
          <Avatar key={id} title={name}>
            <AvatarFallback>{person && !person.tombstone ? initialsOf(name) : "?"}</AvatarFallback>
            <span className="sr-only">{name}</span>
          </Avatar>
        );
      })}
    </AvatarGroup>
  );
}
