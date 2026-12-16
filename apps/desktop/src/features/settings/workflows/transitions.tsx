import { useMemo, useState } from "react";
import { StatusMark } from "@/components/marks";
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
import { SettingsSection } from "@/features/settings/layout/settings-section";
import type { Status_Serialize, Workflow_Serialize } from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";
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

/** A status's mark and name, for the headers of the matrix; the mark is decorative beside the name. */
function MarkedName({ status }: { status: Status_Serialize }) {
  return (
    <span className="inline-flex items-center gap-1.5">
      <span aria-hidden="true" className="inline-flex">
        <StatusMark category={status.category} color={status.color} label={status.name} />
      </span>
      {status.name}
    </span>
  );
}

/**
 * The "Transitions" section of a workflow page: whether an item may move between any two statuses
 * or only along the moves checked in a from x to matrix. A change is a draft until Save sends it
 * (`SetTransitions`); switching to the matrix starts from every move checked, the rule "any move
 * allowed" already is. `statuses` are the live statuses in display order. The draft cannot be
 * edited while Save runs, since an edit then would be about the allow-list that is being replaced.
 */
export function TransitionsSection({
  workflow,
  statuses,
}: {
  workflow: Workflow_Serialize;
  statuses: readonly Status_Serialize[];
}) {
  const command = useCoreCommand();
  const readOnly = useReadOnly();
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
    <SettingsSection
      description="Which statuses an item may move to from each status. Leaving an item where it is is always allowed."
      title="Transitions"
    >
      <li className="flex flex-col gap-4 p-4">
        <RadioGroup
          aria-label="Allowed moves"
          disabled={command.isPending || readOnly}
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
          <div className="w-0 min-w-full">
            {/* Zero intrinsic width: a wide matrix scrolls here instead of widening the page. */}
            <Table aria-label="Allowed moves between statuses" className="w-auto text-ui">
              <TableHeader>
                <TableRow>
                  <TableHead className="h-8 text-xs">From \ To</TableHead>
                  {statuses.map((to) => (
                    <TableHead className="h-8 text-xs" key={to.id}>
                      <MarkedName status={to} />
                    </TableHead>
                  ))}
                </TableRow>
              </TableHeader>
              <TableBody>
                {statuses.map((from) => (
                  <TableRow key={from.id}>
                    <TableHead className="h-8 text-foreground text-ui" scope="row">
                      <MarkedName status={from} />
                    </TableHead>
                    {statuses.map((to) => (
                      <TableCell className="h-8 p-0 text-center" key={to.id}>
                        {from.id === to.id ? (
                          <span aria-hidden className="text-muted-foreground">
                            –
                          </span>
                        ) : (
                          <Checkbox
                            aria-label={`Allow moving from ${from.name} to ${to.name}`}
                            checked={matrix.has(cellKey(from.id, to.id))}
                            disabled={command.isPending || readOnly}
                            onCheckedChange={(checked) =>
                              setDraft({
                                base,
                                mode,
                                matrix: withCell(matrix, from.id, to.id, checked),
                              })
                            }
                          />
                        )}
                      </TableCell>
                    ))}
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </div>
        ) : null}
        {error ? (
          <p className="text-destructive-foreground text-xs" role="alert">
            {error}
          </p>
        ) : null}
        <div className="flex items-center gap-2">
          <Button
            disabled={!dirty || command.isPending || readOnly}
            onClick={() => void save()}
            size="sm"
          >
            Save transitions
          </Button>
          <Button
            disabled={active === null || command.isPending || readOnly}
            onClick={discard}
            size="sm"
            variant="outline"
          >
            Discard changes
          </Button>
        </div>
      </li>
    </SettingsSection>
  );
}
