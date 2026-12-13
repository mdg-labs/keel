import { ArrowDownIcon, ArrowUpIcon, PencilIcon, PlusIcon, Trash2Icon } from "lucide-react";
import { type FormEvent, useState } from "react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { refusalOf } from "@/features/settings/workflows/workflow-data";
import type {
  Command_Deserialize,
  FieldDef_Serialize,
  FieldOption_Serialize,
} from "@/lib/bindings.gen";
import { useCoreCommand } from "@/lib/use-core";
import { DeleteDialog } from "./delete-dialog";
import { liveOptions } from "./field-data";

function Refusal({ text }: { text: string }) {
  return (
    <p className="text-destructive-foreground text-xs" role="alert">
      {text}
    </p>
  );
}

/**
 * One live option of a select field: its name, buttons to move it up and down, to rename it and
 * to delete it. `options` are all the live options in display order and `index` is this one's
 * place in them. A refusal of the core is shown under the row.
 */
function OptionRow({
  field,
  options,
  index,
  onDelete,
}: {
  field: FieldDef_Serialize;
  options: readonly FieldOption_Serialize[];
  index: number;
  onDelete: (option: FieldOption_Serialize) => void;
}) {
  const option = options[index];
  const command = useCoreCommand();
  const [editing, setEditing] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  if (!option) return null;

  async function run(next: Command_Deserialize): Promise<boolean> {
    setError(null);
    try {
      await command.mutateAsync(next);
      return true;
    } catch (failure) {
      setError(refusalOf(failure));
      return false;
    }
  }

  const reorder = (between: [FieldOption_Serialize | undefined, FieldOption_Serialize | undefined]) =>
    void run({
      type: "reorder_field_option",
      field: field.id,
      option: option.id,
      between: [between[0]?.id ?? null, between[1]?.id ?? null],
    });

  async function save(event: FormEvent) {
    event.preventDefault();
    if (!option || editing === null) return;
    if (await run({ type: "rename_field_option", field: field.id, option: option.id, name: editing })) {
      setEditing(null);
    }
  }

  return (
    <li className="flex flex-col gap-1 border-b px-3 py-2 last:border-b-0">
      <div className="flex items-center gap-3">
        {editing === null ? (
          <>
            <span className="min-w-0 flex-1 truncate text-sm" data-slot="option-name">
              {option.name}
            </span>
            <div className="flex items-center gap-1">
              <Button
                aria-label={`Move ${option.name} up`}
                disabled={index === 0}
                onClick={() => reorder([options[index - 2], options[index - 1]])}
                size="icon-sm"
                variant="ghost"
              >
                <ArrowUpIcon />
              </Button>
              <Button
                aria-label={`Move ${option.name} down`}
                disabled={index === options.length - 1}
                onClick={() => reorder([options[index + 1], options[index + 2]])}
                size="icon-sm"
                variant="ghost"
              >
                <ArrowDownIcon />
              </Button>
              <Button
                aria-label={`Rename ${option.name}`}
                onClick={() => {
                  setError(null);
                  setEditing(option.name);
                }}
                size="icon-sm"
                variant="ghost"
              >
                <PencilIcon />
              </Button>
              <Button
                aria-label={`Delete ${option.name}`}
                onClick={() => onDelete(option)}
                size="icon-sm"
                variant="ghost"
              >
                <Trash2Icon />
              </Button>
            </div>
          </>
        ) : (
          <form className="flex flex-1 items-center gap-2" onSubmit={(event) => void save(event)}>
            <Input
              aria-label="Option name"
              autoFocus
              onChange={(event) => setEditing(event.target.value)}
              value={editing}
            />
            <Button disabled={command.isPending} size="sm" type="submit">
              Save
            </Button>
            <Button
              onClick={() => {
                setError(null);
                setEditing(null);
              }}
              size="sm"
              type="button"
              variant="outline"
            >
              Cancel
            </Button>
          </form>
        )}
      </div>
      {error ? <Refusal text={error} /> : null}
    </li>
  );
}

function AddOption({ field }: { field: FieldDef_Serialize }) {
  const command = useCoreCommand();
  const [name, setName] = useState("");
  const [error, setError] = useState<string | null>(null);

  async function submit(event: FormEvent) {
    event.preventDefault();
    setError(null);
    try {
      await command.mutateAsync({ type: "add_field_option", field: field.id, name, after: null });
      setName("");
    } catch (failure) {
      setError(refusalOf(failure));
    }
  }

  return (
    <form className="flex flex-col gap-1" noValidate onSubmit={(event) => void submit(event)}>
      <div className="flex items-center gap-2">
        <Input
          aria-invalid={error !== null}
          aria-label="New option name"
          onChange={(event) => setName(event.target.value)}
          value={name}
        />
        <Button disabled={command.isPending} size="sm" type="submit">
          <PlusIcon />
          Add option
        </Button>
      </div>
      {error ? <Refusal text={error} /> : null}
    </form>
  );
}

/**
 * The options of a select field: the live ones in order, with the controls to rename, reorder
 * and delete them, and a form that adds one last. A deleted option stays on the items that hold
 * it and cannot be chosen again.
 */
export function OptionsEditor({ field }: { field: FieldDef_Serialize }) {
  const options = liveOptions(field);
  const [deleting, setDeleting] = useState<FieldOption_Serialize | null>(null);

  return (
    <div className="flex flex-col gap-3">
      {options.length === 0 ? (
        <p className="text-muted-foreground text-sm">This field has no options yet.</p>
      ) : (
        <ul className="rounded-lg border">
          {options.map((option, index) => (
            <OptionRow field={field} index={index} key={option.id} onDelete={setDeleting} options={options} />
          ))}
        </ul>
      )}
      <AddOption field={field} />
      {deleting ? (
        <DeleteDialog
          command={{ type: "delete_field_option", field: field.id, option: deleting.id }}
          confirmLabel="Delete option"
          description="Items that hold this option keep it and show it as deleted; it cannot be chosen again, and a deleted option does not come back."
          onClose={() => setDeleting(null)}
          title={`Delete option "${deleting.name}"?`}
        />
      ) : null}
    </div>
  );
}
