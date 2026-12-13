import { useState } from "react";
import type { Command_Deserialize } from "@/lib/bindings.gen";
import { CoreError } from "@/lib/core";
import { useCoreCommand } from "@/lib/use-core";

export type EditField =
  | "title"
  | "status"
  | "priority"
  | "start_date"
  | "due_date"
  | "assignees"
  | "parent"
  | "children";

/** What an edit is kept under: a property of the item, or a custom field by its ID. */
export type EditKey = EditField | `field:${string}`;

/**
 * Runs the commands that edit an item. A refused or failed command keeps the message of the error
 * under the field it was for, until that field is edited again. `pending` holds while a command is
 * in flight.
 */
export function useItemEdits() {
  const command = useCoreCommand();
  const [errors, setErrors] = useState<Partial<Record<EditKey, string>>>({});

  /** Runs `edit` for `field`; false when it was refused or failed. */
  async function run(field: EditKey, edit: Command_Deserialize): Promise<boolean> {
    setErrors((previous) => ({ ...previous, [field]: undefined }));
    try {
      await command.mutateAsync(edit);
      return true;
    } catch (error) {
      const message = error instanceof CoreError ? error.message : String(error);
      setErrors((previous) => ({ ...previous, [field]: message }));
      return false;
    }
  }

  return { run, errors, pending: command.isPending };
}
