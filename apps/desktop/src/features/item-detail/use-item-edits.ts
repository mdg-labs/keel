import { createContext, useContext, useEffect, useRef, useState } from "react";
import { toastManager } from "@/components/ui/toast";
import type { Command_Deserialize } from "@/lib/bindings.gen";
import { closeOutcomeUnknown, CoreError, isOutcomeUnknown } from "@/lib/core";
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
 * The key of the item on show, which the detail panel and the item's page provide: their editors
 * can be taken away with a write still unanswered, and the failure is then said under this key.
 */
export const EditedItemKey = createContext<string | undefined>(undefined);

/** What a property is called where its failure is said away from its editor. */
const NAMES: Record<EditField, string> = {
  title: "title",
  status: "status",
  priority: "priority",
  start_date: "start date",
  due_date: "due date",
  assignees: "assignees",
  parent: "parent",
  children: "child items",
};

/** What an edit is said with, beyond its command, once its editor is gone. */
export type Sent = {
  /** What is edited, where the key of the edit does not say it: a custom field. */
  name?: string;
  /** The text of a custom field that is typed into; it goes with the editor. A title is in its command. */
  typed?: string;
};

type Failure = {
  itemKey: string;
  name: string;
  message: string;
  /** The error itself, when it is not known whether the write was made. */
  unknown?: CoreError;
  typed?: string;
};

const copy = (text: string) => navigator.clipboard.writeText(text);

/**
 * Says that it is not known whether a change was saved, in a toast that stays until it is
 * dismissed. It takes the place of the one that does not name the change, while that one still
 * tells of this write. A toast has one action: with a typed text it is "Copy text", and "Dismiss"
 * once the text is copied.
 */
function sayUnknown({ itemKey, name, message, unknown, typed }: Failure & { unknown: CoreError }) {
  closeOutcomeUnknown(unknown);
  const dismiss = { children: "Dismiss", onClick: () => toastManager.close(id) };
  const id: string = toastManager.add({
    type: "error",
    title: `It is not known whether the change to the ${name} of ${itemKey} was saved`,
    description: message,
    timeout: 0,
    actionProps: typed
      ? {
          children: "Copy text",
          onClick: () => void copy(typed).then(() => toastManager.update(id, { actionProps: dismiss })),
        }
      : dismiss,
  });
}

function say(failure: Failure) {
  const { itemKey, name, message, unknown, typed } = failure;
  if (unknown) {
    sayUnknown({ ...failure, unknown });
    return;
  }
  toastManager.add({
    type: "error",
    title: `The change to the ${name} of ${itemKey} was not saved`,
    description: message,
    actionProps: typed ? { children: "Copy text", onClick: () => void copy(typed) } : undefined,
  });
}

/**
 * Runs the commands that edit an item. A refused or failed command keeps the message of the error
 * under the field it was for, until that field is edited again; when edits of one field overlap,
 * only the newest one that was started can leave a message. `pending` holds while a command is in
 * flight.
 *
 * In the detail panel and on the item's page (`EditedItemKey`) a failure is not lost with the
 * editors: one that arrives after they are gone is said in a toast, and so is one that is still on
 * show for a typed text when they go, which may be before it could be read.
 */
export function useItemEdits() {
  const command = useCoreCommand();
  const itemKey = useContext(EditedItemKey);
  const [errors, setErrors] = useState<Partial<Record<EditKey, string>>>({});
  /** The number of the newest edit started for each field. */
  const newest = useRef(new Map<EditKey, number>());
  const started = useRef(0);
  /** The failures of typed texts that are on show. */
  const onShow = useRef(new Map<EditKey, Failure>());
  const gone = useRef(false);

  useEffect(() => {
    gone.current = false;
    const failures = onShow.current;
    return () => {
      gone.current = true;
      for (const failure of failures.values()) say(failure);
      failures.clear();
    };
  }, []);

  /** Runs `edit` for `field`; false when it was refused or failed. */
  async function run(field: EditKey, edit: Command_Deserialize, sent: Sent = {}): Promise<boolean> {
    const own = ++started.current;
    newest.current.set(field, own);
    onShow.current.delete(field);
    setErrors((previous) => ({ ...previous, [field]: undefined }));
    try {
      await command.mutateAsync(edit);
      return true;
    } catch (error) {
      if (newest.current.get(field) === own) {
        const message = error instanceof CoreError ? error.message : String(error);
        setErrors((previous) => ({ ...previous, [field]: message }));
        if (itemKey !== undefined) {
          const name = sent.name ?? NAMES[field as EditField];
          const unknown = isOutcomeUnknown(error) ? error : undefined;
          const title = edit.type === "update_item" ? (edit.title ?? undefined) : undefined;
          const typed = sent.typed ?? title;
          const failure = { itemKey, name, message, unknown, typed };
          if (gone.current) say(failure);
          else if (typed !== undefined) onShow.current.set(field, failure);
        }
      }
      return false;
    }
  }

  return { run, errors, pending: command.isPending };
}
