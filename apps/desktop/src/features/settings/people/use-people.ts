import { useMemo } from "react";
import type { PersonId, PersonKind, Person_Serialize } from "@/lib/bindings.gen";
import type { CoreError } from "@/lib/core";
import { useCoreQuery, useWorkspaceInfo } from "@/lib/use-core";

/** The person migrations and merge normalization write as; no command changes it. */
export const SYSTEM_PERSON: PersonId = "00000000-0000-7000-8000-000000000001";

export function kindLabel(kind: PersonKind): string {
  return kind === "agent" ? "Agent" : "Human";
}

/** A deliberately loose shape check (something@something.tld); the core accepts any email. */
export function isEmail(text: string): boolean {
  return /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(text);
}

/**
 * The people of the workspace: the live ones, the deleted ones that can be restored, and the
 * person the app writes as (`self`, `null` until the workspace info is read).
 */
export function usePeople(): {
  isPending: boolean;
  error: CoreError | null;
  refetch: () => void;
  live: Person_Serialize[];
  deleted: Person_Serialize[];
  self: PersonId | null;
} {
  const people = useCoreQuery({ type: "list_people", include_deleted: true }, "people");
  const info = useWorkspaceInfo();
  const live = useMemo(
    () => (people.data ?? []).filter((person) => !person.tombstone),
    [people.data],
  );
  const deleted = useMemo(
    () => (people.data ?? []).filter((person) => person.tombstone),
    [people.data],
  );
  return {
    isPending: people.isPending,
    error: people.error,
    refetch: () => void people.refetch(),
    live,
    deleted,
    self: info.data?.person.id ?? null,
  };
}
