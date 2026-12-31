import { PlusIcon } from "lucide-react";
import { type RefObject, useState } from "react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { readRequiredFields } from "@/features/items/required-fields";
import type { NodeId, StatusId } from "@/lib/bindings.gen";
import { CoreError, isOutcomeUnknown } from "@/lib/core";
import { useReadOnly } from "@/lib/read-only";
import { useCoreCommand } from "@/lib/use-core";

/**
 * The end of a column: a button that opens a title input (the column's header opens it too, through
 * `open`), and Enter creates a task under the project in this column's status. The input is cleared (unless the user typed something else meanwhile) and keeps focus for the next one; Escape
 * closes it. A project with required fields cannot be filled by a title alone, so the title is
 * handed to `onNeedsFields` (which opens the "New item" dialog with it and the status) instead of
 * creating anything. A failed create keeps the title and shows why; one whose outcome is not known
 * clears it, so that it is not sent twice, and shows the title with why. The caller learns of the
 * created item through `onCreated`. In a read-only workspace the button and the input are disabled.
 */
export function QuickAdd({
  projectId,
  status,
  statusName,
  open,
  onOpenChange,
  inputRef,
  onNeedsFields,
  onCreated,
}: {
  projectId: NodeId;
  status: StatusId;
  statusName: string;
  /** Whether the title input is open; the column owns it, so that its header can open it. */
  open: boolean;
  onOpenChange: (open: boolean) => void;
  inputRef: RefObject<HTMLInputElement | null>;
  onNeedsFields: (title: string, status: StatusId) => void;
  /** Told the ID and the title of an item once it is created, for the caller to check it is shown. */
  onCreated?: (id: string, title: string) => void;
}) {
  const command = useCoreCommand();
  const readOnly = useReadOnly();
  const [title, setTitle] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  // The input stays editable while a title is being submitted: what was typed since is kept.
  function clearIfUnchanged(submitted: string) {
    setTitle((current) => (current === submitted ? "" : current));
  }

  async function submit() {
    const draft = title;
    const typed = draft.trim();
    if (typed === "" || busy || readOnly) return;
    setBusy(true);
    setError(null);
    try {
      if ((await readRequiredFields(projectId)).length > 0) {
        clearIfUnchanged(draft);
        onOpenChange(false);
        onNeedsFields(typed, status);
        return;
      }
      const executed = await command.mutateAsync({
        type: "create_item",
        kind: "task",
        parent: projectId,
        title: typed,
        status,
      });
      const item = executed.created.find((entity) => entity.type === "item");
      if (item) onCreated?.(item.id, typed);
      clearIfUnchanged(draft);
      inputRef.current?.focus();
    } catch (failure) {
      const message = failure instanceof CoreError ? failure.message : String(failure);
      if (isOutcomeUnknown(failure)) {
        // The task may be there, so Enter does not send it again.
        clearIfUnchanged(draft);
        setError(`It is not known whether "${typed}" was added: ${message}`);
      } else {
        setError(message);
      }
    } finally {
      setBusy(false);
    }
  }

  if (!open) {
    return (
      <Button
        aria-label={`Add task to ${statusName}`}
        className="justify-start text-ui sm:text-ui"
        disabled={readOnly}
        onClick={() => onOpenChange(true)}
        size="sm"
        variant="ghost"
      >
        <PlusIcon />
        Add task
      </Button>
    );
  }
  return (
    <form
      className="flex flex-col gap-1"
      onSubmit={(event) => {
        event.preventDefault();
        void submit();
      }}
    >
      <Input
        aria-invalid={error !== null}
        aria-label={`New task title in ${statusName}`}
        autoComplete="off"
        autoFocus
        disabled={readOnly}
        onChange={(event) => setTitle(event.target.value)}
        onKeyDown={(event) => {
          if (event.key !== "Escape") return;
          event.stopPropagation();
          onOpenChange(false);
          setTitle("");
          setError(null);
        }}
        placeholder="Add a task and press Enter"
        ref={inputRef}
        value={title}
      />
      {error ? (
        <p className="text-destructive-foreground text-xs" role="alert">
          {error}
        </p>
      ) : null}
    </form>
  );
}
