import { toastManager } from "@/components/ui/toast";
import type {
  Command_Deserialize,
  Executed_Serialize,
  Workflow_Serialize,
} from "@/lib/bindings.gen";
import { CoreError } from "@/lib/core";
import { useCoreCommand } from "@/lib/use-core";

/** The inputs of a project dialog that a refusal of the core can be about. */
export type ProjectField = "name" | "key" | "workflow";

/**
 * Which input a validation refusal of the core is about, from its message (the `Display` of the
 * core's error, which starts with `invalid: `): the title that is empty or too long, a key prefix
 * that is not 2 to 10 letters or is taken, and a workflow that cannot be given to the project.
 * Any other message is not about one input.
 */
const ABOUT: readonly [ProjectField, RegExp][] = [
  ["name", /^invalid: the title (is empty|has \d+ characters, more than \d+)$/],
  [
    "key",
    /^invalid: (not a project key \(2 to 10 uppercase ASCII letters\): .*|the key prefix [A-Z]+ is already used by a project)$/s,
  ],
  [
    "workflow",
    /^invalid: (workflow \S+ does not exist or is deleted|the workspace has no live workflow to give the project)$/,
  ],
];

export function refusedField(failure: CoreError): ProjectField | null {
  if (failure.error?.kind !== "validation") return null;
  return ABOUT.find(([, pattern]) => pattern.test(failure.message))?.[0] ?? null;
}

/**
 * A key prefix for a project name: the initials of its first four words when it has several, the
 * first four letters of a single word, in capitals and from the letters A to Z only. Empty when
 * that gives fewer than the two letters a prefix needs.
 */
export function suggestKeyPrefix(name: string): string {
  const words = name.match(/[A-Za-z]+/g) ?? [];
  const letters =
    words.length > 1
      ? words
          .slice(0, 4)
          .map((word) => word[0])
          .join("")
      : (words[0] ?? "").slice(0, 4);
  return letters.length >= 2 ? letters.toUpperCase() : "";
}

/** The workflow a project without an explicit one gets, as the core picks it: the oldest live one. */
export function defaultWorkflow(workflows: readonly Workflow_Serialize[]): Workflow_Serialize | null {
  const live = workflows.filter((workflow) => !workflow.tombstone);
  return (
    live.reduce<Workflow_Serialize | null>((oldest, candidate) => {
      if (oldest === null) return candidate;
      const earlier =
        candidate.audit.created_at !== oldest.audit.created_at
          ? candidate.audit.created_at < oldest.audit.created_at
          : candidate.id < oldest.id;
      return earlier ? candidate : oldest;
    }, null)
  );
}

/**
 * Runs the project commands of the dialogs and the trash. A workspace that is read-only refuses
 * every command: that is shown as a toast and the call gives `null`; any other failure is thrown
 * for the caller to place.
 */
export function useProjectCommand() {
  const command = useCoreCommand();
  return {
    isPending: command.isPending,
    async run(next: Command_Deserialize): Promise<Executed_Serialize | null> {
      try {
        return await command.mutateAsync(next);
      } catch (failure) {
        if (failure instanceof CoreError && failure.readOnly) {
          toastManager.add({
            type: "error",
            title: "This workspace is read-only",
            description: failure.message,
          });
          return null;
        }
        throw failure;
      }
    },
  };
}
