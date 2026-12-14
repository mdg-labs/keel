import { ArrowDownIcon, ArrowUpIcon, PencilIcon, Trash2Icon } from "lucide-react";
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { DuplicateBadge } from "@/features/markers/workspace-markers";
import type { Command_Deserialize, Status_Serialize } from "@/lib/bindings.gen";
import { useCoreCommand } from "@/lib/use-core";
import { CategorySelect } from "./status-controls";
import { refusalOf } from "./workflow-data";

/**
 * One live status of a workflow: its name and colour, its category, buttons to move it up and
 * down, to rename it and to delete it. `statuses` are all the live statuses in display order and
 * `index` is this one's place in them. A status marked as a duplicate name (`duplicate`) shows the
 * badge and a "Rename…" button that opens the same rename as the pencil button. A refusal of the
 * core is shown under the row.
 */
export function StatusRow({
  statuses,
  index,
  duplicate,
  onRename,
  onDelete,
}: {
  statuses: readonly Status_Serialize[];
  index: number;
  duplicate: boolean;
  onRename: (status: Status_Serialize) => void;
  onDelete: (status: Status_Serialize) => void;
}) {
  const status = statuses[index];
  const command = useCoreCommand();
  const [error, setError] = useState<string | null>(null);
  if (!status) return null;

  async function run(next: Command_Deserialize) {
    setError(null);
    try {
      await command.mutateAsync(next);
    } catch (failure) {
      setError(refusalOf(failure));
    }
  }

  const reorder = (between: [Status_Serialize | undefined, Status_Serialize | undefined]) =>
    void run({
      type: "reorder_status",
      status: status.id,
      between: [between[0]?.id ?? null, between[1]?.id ?? null],
    });

  return (
    <li className="flex flex-col gap-1 border-b px-3 py-2 last:border-b-0">
      <div className="flex items-center gap-3">
        <span
          aria-hidden
          className="size-3 shrink-0 rounded-full"
          data-slot="status-color"
          style={{ backgroundColor: status.color }}
        />
        <span className="min-w-0 flex-1 truncate font-medium text-sm">{status.name}</span>
        {duplicate ? (
          <>
            <DuplicateBadge kind="name" />
            <Button onClick={() => onRename(status)} size="xs" variant="outline">
              Rename…
            </Button>
          </>
        ) : null}
        <div className="w-40">
          <CategorySelect
            invalid={error !== null}
            label={`Category of ${status.name}`}
            onChange={(category) =>
              void run({ type: "set_status_category", status: status.id, category })
            }
            value={status.category}
          />
        </div>
        <div className="flex items-center gap-1">
          <Button
            aria-label={`Move ${status.name} up`}
            disabled={index === 0}
            onClick={() => reorder([statuses[index - 2], statuses[index - 1]])}
            size="icon-sm"
            variant="ghost"
          >
            <ArrowUpIcon />
          </Button>
          <Button
            aria-label={`Move ${status.name} down`}
            disabled={index === statuses.length - 1}
            onClick={() => reorder([statuses[index + 1], statuses[index + 2]])}
            size="icon-sm"
            variant="ghost"
          >
            <ArrowDownIcon />
          </Button>
          <Button
            aria-label={`Rename ${status.name}`}
            onClick={() => onRename(status)}
            size="icon-sm"
            variant="ghost"
          >
            <PencilIcon />
          </Button>
          <Button
            aria-label={`Delete ${status.name}`}
            onClick={() => onDelete(status)}
            size="icon-sm"
            variant="ghost"
          >
            <Trash2Icon />
          </Button>
        </div>
      </div>
      {error ? (
        <p className="pl-6 text-destructive-foreground text-xs" role="alert">
          {error}
        </p>
      ) : null}
    </li>
  );
}
