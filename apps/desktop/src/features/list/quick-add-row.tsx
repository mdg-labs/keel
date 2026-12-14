import { useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { readRequiredFields } from "@/features/items/required-fields";
import type { NodeId } from "@/lib/bindings.gen";
import { CoreError } from "@/lib/core";
import { useCoreCommand } from "@/lib/use-core";

/**
 * The row at the end of the list that adds a task: a title and Enter create it under the project
 * in the workflow's initial status, and the input is cleared and keeps focus for the next one. A
 * project with required fields cannot be filled by a title alone, so the title is handed to
 * `onNeedsFields` (which opens the "New item" dialog with it) instead of creating anything. A
 * failed create keeps the title and shows why. The caller learns of the created item through
 * `onCreated`.
 */
export function QuickAddRow({
  projectId,
  onNeedsFields,
  onCreated,
}: {
  projectId: NodeId;
  onNeedsFields: (title: string) => void;
  /** Told the ID and the title of an item once it is created, for the caller to check it is shown. */
  onCreated?: (id: string, title: string) => void;
}) {
  const command = useCoreCommand();
  const input = useRef<HTMLInputElement>(null);
  const [title, setTitle] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function submit() {
    const typed = title.trim();
    if (typed === "" || busy) return;
    setBusy(true);
    setError(null);
    try {
      if ((await readRequiredFields(projectId)).length > 0) {
        setTitle("");
        onNeedsFields(typed);
        return;
      }
      const executed = await command.mutateAsync({
        type: "create_item",
        kind: "task",
        parent: projectId,
        title: typed,
      });
      const item = executed.created.find((entity) => entity.type === "item");
      if (item) onCreated?.(item.id, typed);
      setTitle("");
      input.current?.focus();
    } catch (failure) {
      setError(failure instanceof CoreError ? failure.message : String(failure));
    } finally {
      setBusy(false);
    }
  }

  return (
    <form
      className="flex flex-col gap-1"
      onSubmit={(event) => {
        event.preventDefault();
        void submit();
      }}
    >
      <div className="flex items-center gap-2">
        <Input
          aria-invalid={error !== null}
          aria-label="New task title"
          autoComplete="off"
          onChange={(event) => setTitle(event.target.value)}
          placeholder="Add a task and press Enter"
          ref={input}
          value={title}
        />
        <Button disabled={busy || title.trim() === ""} size="sm" type="submit" variant="outline">
          Add task
        </Button>
      </div>
      {error ? (
        <p className="text-destructive-foreground text-xs" role="alert">
          {error}
        </p>
      ) : null}
    </form>
  );
}
