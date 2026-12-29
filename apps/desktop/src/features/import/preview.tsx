// What the dialog shows of a plan: the problems and the first rows. Every text comes from the
// file, so it is drawn as text and cut or wrapped to the dialog's width.
import { CircleAlertIcon } from "lucide-react";
import { type ReactNode, useId } from "react";
import { GROUP_LABEL } from "@/components/form-field";
import { PriorityMark } from "@/components/marks";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { PRIORITY_LABELS } from "@/features/filters/describe";
import type {
  CsvFault,
  CsvImportColumn_Serialize,
  CsvImportPreview_Serialize,
  CsvPreviewRow_Serialize,
  CsvProblem_Serialize,
  NodeKind,
  Priority,
} from "@/lib/bindings.gen";

const KINDS: Record<NodeKind, string> = {
  project: "Project",
  epic: "Epic",
  task: "Task",
  subtask: "Subtask",
};

const SCROLLER = "overflow-auto rounded-card border outline-none focus-visible:ring-2 focus-visible:ring-ring";

/**
 * How the dialog's choice of a target for each column puts a fault right. It maps columns by their
 * place to one field each, so the faults of a mapping by name cannot come up in it.
 */
const REMEDIES: Partial<Record<CsvFault, string>> = {
  no_title: "choose Title for a column under Columns",
  title_ignored: "choose Title for it or for another column under Columns",
};

function reasonText({ reason, fault }: CsvProblem_Serialize): string {
  const remedy = fault ? REMEDIES[fault] : undefined;
  return remedy ? `${reason}; ${remedy}` : reason;
}

export function Problems({ preview }: { preview: CsvImportPreview_Serialize }) {
  const heading = useId();
  const { problems, problem_total: total } = preview;
  if (total === 0) return null;
  return (
    <section aria-labelledby={heading} className="flex flex-col gap-1.5">
      <h3 className={GROUP_LABEL} id={heading}>
        {total === 1 ? "1 problem" : `${total} problems`}
      </h3>
      <p className="text-muted-foreground text-xs">
        Nothing is imported while the file has a problem.
      </p>
      <div aria-labelledby={heading} className={`max-h-48 ${SCROLLER}`} role="group" tabIndex={0}>
        <Table className="table-fixed text-xs">
          <TableHeader>
            <TableRow>
              <TableHead className="h-7 w-16">Row</TableHead>
              <TableHead className="h-7 w-32">Column</TableHead>
              <TableHead className="h-7">Reason</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {problems.map((problem, index) => (
              <TableRow key={index}>
                <TableCell className="py-1.5 align-top leading-4 tabular-nums">{problem.row}</TableCell>
                <TableCell className="wrap-anywhere whitespace-normal py-1.5 align-top leading-4">
                  {problem.column ?? "—"}
                </TableCell>
                <TableCell className="wrap-anywhere whitespace-normal py-1.5 align-top leading-4">
                  {reasonText(problem)}
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      </div>
      {total > problems.length ? (
        <p className="text-muted-foreground text-xs">
          {total - problems.length} more are not listed.
        </p>
      ) : null}
    </section>
  );
}

function PriorityValue({ priority }: { priority: Priority }) {
  return (
    <span className="flex items-center gap-1.5">
      {/* The name beside the mark says the level, so it is not read twice. */}
      <span aria-hidden="true" className="inline-flex shrink-0">
        <PriorityMark priority={priority} />
      </span>
      {PRIORITY_LABELS[priority]}
    </span>
  );
}

function cellOf({ values }: CsvPreviewRow_Serialize, column: CsvImportColumn_Serialize): ReactNode {
  if (column.kind === "field") {
    return values.fields.find((field) => field.field === column.field)?.value ?? "";
  }
  switch (column.target) {
    case "title":
      return values.title;
    case "type":
      return KINDS[values.type];
    case "parent":
      if (!values.parent) return "";
      return values.parent.type === "row" ? `Row ${values.parent.row}` : values.parent.key;
    case "status":
      return values.status ?? "";
    case "priority":
      return values.priority ? <PriorityValue priority={values.priority} /> : "";
    case "assignees":
      return values.assignees.join("; ");
    case "start":
      return values.start_date ?? "";
    case "due":
      return values.due_date ?? "";
    case "description":
      return values.description;
    default:
      return "";
  }
}

function ProblemMark() {
  return (
    <span className="flex items-center gap-1 text-destructive-foreground">
      <CircleAlertIcon aria-hidden="true" className="size-3 shrink-0" />
      Problem
    </span>
  );
}

/**
 * The first rows as they would be created, under the file's names of the columns that are read.
 * The key column is not among them: it only names rows for the parents of others.
 */
export function Rows({ preview }: { preview: CsvImportPreview_Serialize }) {
  const heading = useId();
  const read = preview.columns
    .map((column, position) => ({ column, position }))
    .filter(
      ({ column }) =>
        (column.kind === "fixed" || column.kind === "field") && column.target !== "key",
    );
  if (preview.rows.length === 0) return null;
  return (
    <section aria-labelledby={heading} className="flex flex-col gap-1.5">
      <h3 className={GROUP_LABEL} id={heading}>
        Preview
      </h3>
      <p className="text-muted-foreground text-xs">
        The first {preview.rows.length} of {preview.row_total} rows, as they would be created.
      </p>
      <div aria-labelledby={heading} className={SCROLLER} role="group" tabIndex={0}>
        <Table className="text-xs">
          <TableHeader>
            <TableRow>
              <TableHead className="h-7">Row</TableHead>
              {read.map(({ column, position }) => (
                <TableHead className="h-7" key={position}>
                  <span className="block max-w-48 truncate leading-4" title={column.column}>
                    {column.column}
                  </span>
                </TableHead>
              ))}
            </TableRow>
          </TableHeader>
          <TableBody>
            {preview.rows.map((row) => (
              <TableRow key={row.values.row}>
                <TableCell className="py-1.5 leading-4 tabular-nums">
                  <span className="flex items-center gap-1">
                    {row.values.row}
                    {row.has_row_problem ? (
                      <CircleAlertIcon
                        aria-label="This row has a problem"
                        className="size-3 shrink-0 text-destructive-foreground"
                        role="img"
                      />
                    ) : null}
                  </span>
                </TableCell>
                {read.map(({ column, position }) => (
                  <TableCell className="py-1.5 leading-4" key={position}>
                    {row.problem_columns.includes(column.column) ? (
                      <ProblemMark />
                    ) : (
                      <span className="block max-w-48 truncate">{cellOf(row, column)}</span>
                    )}
                  </TableCell>
                ))}
              </TableRow>
            ))}
          </TableBody>
        </Table>
      </div>
    </section>
  );
}
