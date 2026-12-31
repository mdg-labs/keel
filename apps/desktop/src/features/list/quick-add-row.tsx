import { PlusIcon } from "lucide-react";
import { type RefObject, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Tooltip, TooltipPopup, TooltipTrigger } from "@/components/ui/tooltip";
import { readRequiredFields } from "@/features/items/required-fields";
import type { NodeId } from "@/lib/bindings.gen";
import { CoreError, isOutcomeUnknown } from "@/lib/core";
import { useReadOnly } from "@/lib/read-only";
import { useCoreCommand } from "@/lib/use-core";
import type { CreatePreset } from "./groups";

/**
 * The "Add item" row at the end of the list, and of each group (docs/design.md section 6.3): a
 * plus icon (the button that adds, for a pointer) and a field in the row's metrics. A title and Enter create a task under the project
 * in the workflow's initial status, with what `preset` (a group's value) puts on top of that, and
 * the field is cleared (unless something else was typed meanwhile) and keeps focus for the next one. A project with required fields cannot be
 * filled by a title alone, so the title and `preset` are handed to `onNeedsFields` (which opens the
 * "New item" dialog with them) instead of creating anything. A failed create keeps the title and shows why; one
 * whose outcome is not known clears it, so that it is not sent twice, and shows the title with why. The
 * caller learns of the created item through `onCreated`. In a read-only workspace the field and the
 * button are disabled.
 */
export function QuickAddRow({
  projectId,
  preset,
  label = "New task title",
  submitLabel = "Add task",
  inputRef,
  onNeedsFields,
  onCreated,
}: {
  projectId: NodeId;
  preset?: CreatePreset;
  /** The accessible name of the field. */
  label?: string;
  /** The name of the plus button, which submits the field like Enter does. */
  submitLabel?: string;
  /** Lets the caller focus the field (the empty state's action, a group's add button). */
  inputRef?: RefObject<HTMLInputElement | null>;
  onNeedsFields: (title: string, preset?: CreatePreset) => void;
  /** Told the ID and the title of an item once it is created, for the caller to check it is shown. */
  onCreated?: (id: string, title: string) => void;
}) {
  const command = useCoreCommand();
  const readOnly = useReadOnly();
  const own = useRef<HTMLInputElement>(null);
  const input = inputRef ?? own;
  const [title, setTitle] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  // The field stays editable while a title is being submitted: what was typed since is kept.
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
        onNeedsFields(typed, preset);
        return;
      }
      const executed = await command.mutateAsync({
        type: "create_item",
        kind: "task",
        parent: projectId,
        title: typed,
        ...preset,
      });
      const item = executed.created.find((entity) => entity.type === "item");
      if (item) onCreated?.(item.id, typed);
      clearIfUnchanged(draft);
      input.current?.focus();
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

  return (
    <div
      className="flex min-h-9 flex-wrap items-center gap-x-2 border-b px-3 py-0.5 text-ui has-[input:focus-visible]:ring-2 has-[input:focus-visible]:ring-ring has-[input:focus-visible]:ring-inset"
      role="row"
    >
      <form
        className="flex min-w-0 flex-1 items-center gap-2"
        onSubmit={(event) => {
          event.preventDefault();
          void submit();
        }}
        role="cell"
      >
        <Tooltip>
          <TooltipTrigger
            render={
              <Button
                aria-label={submitLabel}
                className="-ms-1.5 shrink-0 text-muted-foreground"
                disabled={busy || readOnly}
                size="icon-xs"
                type="submit"
                variant="ghost"
              />
            }
          >
            <PlusIcon className="size-3.5" />
          </TooltipTrigger>
          <TooltipPopup>{submitLabel}</TooltipPopup>
        </Tooltip>
        <Input
          aria-invalid={error !== null}
          aria-label={label}
          autoComplete="off"
          className="min-w-0 flex-1 **:data-[slot=input]:px-0 **:data-[slot=input]:text-ui"
          disabled={readOnly}
          onChange={(event) => setTitle(event.target.value)}
          placeholder="Add item"
          ref={input}
          size="sm"
          unstyled
          value={title}
        />
      </form>
      {error ? (
        <p className="w-full ps-6 text-destructive-foreground text-xs" role="alert">
          {error}
        </p>
      ) : null}
    </div>
  );
}
