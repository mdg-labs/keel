import { useQueryClient } from "@tanstack/react-query";
import { ArrowRightIcon, FileSpreadsheetIcon } from "lucide-react";
import { useEffect, useId, useState } from "react";
import { FormError, GROUP_LABEL } from "@/components/form-field";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogClose,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogPanel,
  DialogPopup,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  Select,
  SelectItem,
  SelectPopup,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Skeleton } from "@/components/ui/skeleton";
import { Delayed, EmptyState, ErrorState } from "@/features/shell/states";
import { useSwallowShortcuts } from "@/features/shell/use-swallow-shortcuts";
import { folderName } from "@/features/workspaces/use-workspaces";
import type { CsvImportColumn_Serialize, FieldDef_Serialize } from "@/lib/bindings.gen";
import { onWorkspaceSwitched } from "@/lib/core";
import { useCoreQuery } from "@/lib/use-core";
import {
  applyImport,
  type Choice,
  chooseTarget,
  closeImport,
  dropImport,
  type OpenImport,
  planImport,
  type Report,
  retryFileDialog,
  tasksCreated,
  useImport,
} from "./import";
import { Problems, Rows } from "./preview";
import { useReadOnlyReason } from "./read-only-reason";

/** The values of the choice of a column that are no target of the core. */
const IGNORE = "ignore";
const UNMAPPED = "unmapped";

const TARGETS = [
  { value: IGNORE, label: "Ignore" },
  { value: "title", label: "Title" },
  { value: "type", label: "Type" },
  { value: "parent", label: "Parent" },
  { value: "status", label: "Status" },
  { value: "priority", label: "Priority" },
  { value: "assignees", label: "Assignees" },
  { value: "start", label: "Start date" },
  { value: "due", label: "Due date" },
  { value: "description", label: "Description" },
  { value: "key", label: "Key (names parents)" },
];

function chosenValue(column: CsvImportColumn_Serialize, choice: Choice | undefined): string {
  if (choice) return choice.target === "" ? IGNORE : choice.target;
  switch (column.kind) {
    case "fixed":
      return column.target ?? UNMAPPED;
    case "field":
      return `field:${column.field}`;
    case "ignored":
      return IGNORE;
    case "unmapped":
      return UNMAPPED;
  }
}

function Columns({ flow, fields }: { flow: OpenImport; fields: FieldDef_Serialize[] }) {
  const heading = useId();
  if (!flow.preview) return null;
  const targets = [
    ...TARGETS,
    ...fields.map((field) => ({ value: `field:${field.id}`, label: field.name })),
  ];
  const items = [{ value: UNMAPPED, label: "Not mapped" }, ...targets];
  return (
    <section aria-labelledby={heading} className="flex flex-col gap-1.5">
      <h3 className={GROUP_LABEL} id={heading}>
        Columns
      </h3>
      <ul aria-labelledby={heading} className="flex flex-col gap-1">
        {flow.preview.columns.map((column, position) => (
          <li className="flex items-center gap-2" key={position}>
            <span className="min-w-0 flex-1 truncate text-ui" title={column.column}>
              {column.column}
            </span>
            <ArrowRightIcon aria-hidden="true" className="size-3.5 shrink-0 text-muted-foreground" />
            <Select
              disabled={flow.applying}
              items={items}
              onValueChange={(next) => {
                if (next === null) return;
                const value = next as string;
                chooseTarget(position, column.column, value === IGNORE ? "" : value);
              }}
              value={chosenValue(column, flow.choices.get(position))}
            >
              <SelectTrigger
                aria-label={`Target of column ${position + 1}: ${column.column}`}
                className="w-48 shrink-0"
                size="sm"
              >
                <SelectValue />
              </SelectTrigger>
              <SelectPopup alignItemWithTrigger={false}>
                {targets.map((target) => (
                  <SelectItem key={target.value} value={target.value}>
                    {target.label}
                  </SelectItem>
                ))}
              </SelectPopup>
            </Select>
          </li>
        ))}
      </ul>
    </section>
  );
}

function Reading() {
  return (
    <div aria-label="Reading the file" className="flex flex-col gap-2" role="status">
      {[0, 1, 2, 3].map((row) => (
        <div className="flex items-center gap-2" key={row}>
          <Skeleton className="h-4 flex-1" />
          <Skeleton className="h-7 w-48 shrink-0" />
        </div>
      ))}
    </div>
  );
}

function WriteReport({ report, project }: { report: Report; project: string }) {
  return (
    <div className="wrap-anywhere">
      <ErrorState
        error={{
          message:
            report.type === "written"
              ? report.failure
              : `Look in ${project} before you import the file again. ${report.message}`,
        }}
        title={
          report.type === "written"
            ? `${tasksCreated(report.tasks)}, but the write reported an error`
            : "It is not known whether the tasks were created"
        }
      />
    </div>
  );
}

function Content({
  flow,
  readOnlyReason,
}: {
  flow: OpenImport;
  readOnlyReason: string | null;
}) {
  const client = useQueryClient();
  const fields = useCoreQuery(
    { type: "list_fields", project: flow.project.id, include_deleted: false },
    "fields",
  );
  const { preview, planFailure, applyFailure } = flow;

  if (planFailure !== null) {
    return (
      <ErrorState
        error={{ message: planFailure }}
        onRetry={flow.file === null ? () => retryFileDialog(client) : planImport}
        title={
          flow.file === null ? "The file dialog could not be opened" : "The file could not be read"
        }
      />
    );
  }
  return (
    <div className="flex flex-col gap-4">
      {applyFailure !== null ? (
        <div className="flex flex-col items-start gap-2">
          <FormError className="wrap-anywhere">{applyFailure}</FormError>
          <Button onClick={planImport} size="xs" variant="outline">
            Check again
          </Button>
        </div>
      ) : null}
      {readOnlyReason !== null ? <FormError>{readOnlyReason}</FormError> : null}
      {fields.isError && !fields.data ? (
        <ErrorState
          error={fields.error}
          onRetry={() => void fields.refetch()}
          title="The fields could not be loaded"
        />
      ) : null}
      {preview === null || fields.isPending ? (
        <Delayed>
          <Reading />
        </Delayed>
      ) : (
        <div aria-busy={flow.planning} className="flex min-w-0 flex-col gap-4">
          {flow.planning ? (
            <p className="text-muted-foreground text-xs" role="status">
              Checking the file again…
            </p>
          ) : null}
          {fields.data ? <Columns fields={fields.data} flow={flow} /> : null}
          <Problems preview={preview} />
          {preview.row_total === 0 && preview.problem_total === 0 ? (
            <EmptyState
              description="Choose a file with a row for each task under its header line."
              icon={FileSpreadsheetIcon}
              size="compact"
              title="The file has no rows to import"
            />
          ) : null}
          <Rows preview={preview} />
        </div>
      )}
    </div>
  );
}

/**
 * The dialog of an import from the moment a file is chosen: the columns with what each is read
 * as, the problems, the first rows and the import. It cannot be closed and lets no Ctrl or Meta
 * shortcut through while the import runs.
 */
export function ImportDialog() {
  const state = useImport();
  const readOnlyReason = useReadOnlyReason();
  const open = state.step === "open";
  const applying = state.step === "open" && state.applying;
  useSwallowShortcuts(applying);
  // What was on show last stays while the dialog fades out.
  const [last, setLast] = useState<OpenImport | null>(null);
  if (state.step === "open" && last !== state) setLast(state);
  const flow = state.step === "open" ? state : last;

  // An import is of the open workspace: it goes with a switch, and with the shell that shows it.
  useEffect(() => {
    const stop = onWorkspaceSwitched(dropImport);
    return () => {
      stop();
      dropImport();
    };
  }, []);

  const ready =
    flow !== null &&
    flow.preview !== null &&
    !flow.planning &&
    flow.planFailure === null &&
    flow.applyFailure === null &&
    flow.preview.problem_total === 0 &&
    flow.preview.row_total > 0 &&
    readOnlyReason === null;

  return (
    <Dialog
      onOpenChange={(next) => {
        if (!next) closeImport();
      }}
      open={open}
    >
      <DialogPopup className="max-w-3xl" closeProps={{ disabled: applying }}>
        {flow ? (
          <>
            <DialogHeader>
              <DialogTitle>Import tasks from CSV</DialogTitle>
              <DialogDescription className="wrap-anywhere">
                Creates tasks in {flow.project.title}
                {flow.file === null ? "" : ` from ${folderName(flow.file)}`}.
              </DialogDescription>
            </DialogHeader>
            <DialogPanel>
              {flow.report ? (
                <WriteReport project={flow.project.title} report={flow.report} />
              ) : (
                <Content flow={flow} readOnlyReason={readOnlyReason} />
              )}
            </DialogPanel>
            <DialogFooter>
              <DialogClose disabled={applying} render={<Button variant="outline" />}>
                {flow.report ? "Close" : "Cancel"}
              </DialogClose>
              {flow.report ? null : (
                <Button disabled={!ready} loading={applying} onClick={() => void applyImport()}>
                  Import
                </Button>
              )}
            </DialogFooter>
          </>
        ) : null}
      </DialogPopup>
    </Dialog>
  );
}
