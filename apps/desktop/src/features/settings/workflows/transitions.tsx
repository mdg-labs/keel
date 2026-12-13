import { useMemo, useState } from "react";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Label } from "@/components/ui/label";
import { Radio, RadioGroup } from "@/components/ui/radio-group";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import type { Status_Serialize, Workflow_Serialize } from "@/lib/bindings.gen";
import { useCoreCommand } from "@/lib/use-core";
import {
  cellKey,
  fullMatrix,
  type Matrix,
  matrixToPairs,
  pairsToMatrix,
  sameMatrix,
  withCell,
} from "./matrix";
import { refusalOf } from "./workflow-data";

type Mode = "any" | "matrix";

/**
 * The "Transitions" section of a workflow page: whether an item may move between any two statuses
 * or only along the moves checked in a from x to matrix. A change is a draft until Save sends it
 * (`SetTransitions`); switching to the matrix starts from every move checked, the rule "any move
 * allowed" already is. `statuses` are the live statuses in display order.
 */
export function TransitionsSection({
  workflow,
  statuses,
}: {
  workflow: Workflow_Serialize;
  statuses: readonly Status_Serialize[];
}) {
  const command = useCoreCommand();
  // The draft is about the allow-list it was started from: once the stored one changes (after a
  // save, or a change made elsewhere) the draft no longer applies and the stored one shows.
  const [draft, setDraft] = useState<{ base: string; mode: Mode; matrix: Matrix } | null>(null);
  const [error, setError] = useState<string | null>(null);

  const base = JSON.stringify(workflow.transitions);
  const storedMode: Mode = workflow.transitions === null ? "any" : "matrix";
  const storedMatrix = useMemo(
    () => pairsToMatrix(workflow.transitions ?? [], statuses),
    [workflow.transitions, statuses],
  );
  const active = draft?.base === base ? draft : null;
  const mode = active?.mode ?? storedMode;
  const matrix = active?.matrix ?? (storedMode === "any" ? fullMatrix(statuses) : storedMatrix);
  const dirty = mode !== storedMode || (mode === "matrix" && !sameMatrix(matrix, storedMatrix));

  async function save() {
    setError(null);
    try {
      await command.mutateAsync({
        type: "set_transitions",
        workflow: workflow.id,
        transitions: mode === "any" ? null : matrixToPairs(matrix, statuses),
      });
    } catch (failure) {
      setError(refusalOf(failure));
    }
  }

  function discard() {
    setDraft(null);
    setError(null);
  }

  return (
    <section aria-labelledby="workflow-transitions" className="flex flex-col gap-3">
      <div className="flex flex-col gap-1">
        <h2 className="font-medium text-base" id="workflow-transitions">
          Transitions
        </h2>
        <p className="text-muted-foreground text-sm">
          Which statuses an item may move to from each status. Leaving an item where it is is always
          allowed.
        </p>
      </div>
      <RadioGroup
        aria-label="Allowed moves"
        onValueChange={(next) => setDraft({ base, mode: next as Mode, matrix })}
        value={mode}
      >
        <Label>
          <Radio value="any" />
          Any move allowed
        </Label>
        <Label>
          <Radio value="matrix" />
          Only the moves checked below
        </Label>
      </RadioGroup>
      {mode === "matrix" ? (
        <Table aria-label="Allowed moves between statuses" className="w-auto">
          <TableHeader>
            <TableRow>
              <TableHead>From \ To</TableHead>
              {statuses.map((to) => (
                <TableHead key={to.id}>{to.name}</TableHead>
              ))}
            </TableRow>
          </TableHeader>
          <TableBody>
            {statuses.map((from) => (
              <TableRow key={from.id}>
                <TableHead scope="row">{from.name}</TableHead>
                {statuses.map((to) => (
                  <TableCell key={to.id}>
                    {from.id === to.id ? (
                      <span aria-hidden className="text-muted-foreground">
                        –
                      </span>
                    ) : (
                      <Checkbox
                        aria-label={`Allow moving from ${from.name} to ${to.name}`}
                        checked={matrix.has(cellKey(from.id, to.id))}
                        onCheckedChange={(checked) =>
                          setDraft({ base, mode, matrix: withCell(matrix, from.id, to.id, checked) })
                        }
                      />
                    )}
                  </TableCell>
                ))}
              </TableRow>
            ))}
          </TableBody>
        </Table>
      ) : null}
      {error ? (
        <p className="text-destructive-foreground text-xs" role="alert">
          {error}
        </p>
      ) : null}
      <div className="flex items-center gap-2">
        <Button disabled={!dirty || command.isPending} onClick={() => void save()} size="sm">
          Save transitions
        </Button>
        <Button disabled={active === null || command.isPending} onClick={discard} size="sm" variant="outline">
          Discard changes
        </Button>
      </div>
    </section>
  );
}
