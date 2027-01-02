import { emit } from "@tauri-apps/api/event";
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import type {
  ChangedEntity,
  ColumnKey,
  CommandError,
  Command_Serialize,
  CsvImportColumn_Serialize,
  CsvImportOutcome_Serialize,
  CsvImportPreview_Serialize,
  CsvImportRow_Serialize,
  CsvPositionMapping,
  CsvProblem_Serialize,
  CustomOp,
  DateFilter,
  DependencyRow_Serialize,
  Dependency_Serialize,
  DroppedValue,
  Executed_Serialize,
  FieldDef_Serialize,
  FieldType,
  Filter_Serialize,
  GroupKey,
  HistoryEntry_Serialize,
  Marker,
  NodeKind,
  Node_Serialize,
  Patch,
  Person_Serialize,
  Place,
  Predicate_Serialize,
  QueryResult_Serialize,
  Query_Serialize,
  SavedView_Serialize,
  SearchMatch_Serialize,
  SortKey,
  StatusCategory,
  Status_Serialize,
  SyncedFolder,
  ViewScope,
  WorkspaceBackup,
  WorkspaceInfo_Serialize,
  WorkspaceRestore_Serialize,
  WorkspaceSummary_Serialize,
  Workflow_Serialize,
} from "@/lib/bindings.gen";
import { resetWorkspaceReadOnly } from "@/lib/core";

export const PERSON = "018f0000-0000-7000-8000-000000000001";
const audit = { created_at: 0, created_by: PERSON, updated_at: 0, updated_by: PERSON };

/** A project, epic, task or subtask as the core answers it. */
export function node(id: string, kind: NodeKind, key: string, title: string): Node_Serialize {
  return {
    id,
    kind,
    title,
    key,
    key_aliases: [],
    status: null,
    workflow: null,
    enabled_fields: [],
    next_item_number: null,
    assignees: [],
    start_date: null,
    due_date: null,
    priority: null,
    rank: "80",
    field_values: {},
    attachments: [],
    audit,
    tombstone: null,
  };
}

/** A person as the core answers it; `deleted` makes it a tombstoned one. */
export function person(id: string, displayName: string, deleted = false): Person_Serialize {
  return {
    id,
    kind: "human",
    display_name: displayName,
    email: null,
    audit,
    tombstone: deleted ? { deleted_at: 0, deleted_by: PERSON } : null,
  };
}

/** A workflow with the given statuses, in the order given. */
export function workflow(id: string, statuses: Pick<Status_Serialize, "id" | "name" | "category" | "color">[]): Workflow_Serialize {
  return {
    id,
    name: "Default",
    statuses: statuses.map((status, index) => ({
      ...status,
      rank: String(index + 1),
      tombstone: null,
    })),
    transitions: null,
    audit,
    tombstone: null,
  };
}

/** A live saved view as the core answers it: a list of the workspace, with no filter, sort or grouping, unless `parts` says otherwise. */
export function savedView(
  id: string,
  name: string,
  parts: Partial<Omit<SavedView_Serialize, "id" | "name">> = {},
): SavedView_Serialize {
  return {
    id,
    name,
    kind: "list",
    scope: { type: "workspace" },
    filter: { type: "and", value: [] },
    sort: [],
    group_by: null,
    columns: [],
    rank: "80",
    audit,
    tombstone: null,
    ...parts,
  };
}

/** A live custom field with the given options (names, in order), as the core answers it. */
export function field(
  id: string,
  name: string,
  fieldType: FieldType,
  options: string[] = [],
): FieldDef_Serialize {
  return {
    id,
    name,
    field_type: fieldType,
    options: options.map((optionName, index) => ({
      id: `${id}-o${index + 1}`,
      name: optionName,
      rank: String(index + 1),
      tombstone: null,
    })),
    required: false,
    audit,
    tombstone: null,
  };
}

/** What the mock knows of a backup file: the workspace it holds. */
export type MockBackup = {
  id: string;
  name: string;
  attachmentsInBackup?: boolean;
  /** A newer Keel wrote the workspace. */
  readOnly?: boolean;
};

/** A CSV file the mock can plan an import of: its header and the cells of its rows. */
export type MockCsv = { header: string[]; rows: string[][] };

/** The targets a column can be read as by its name, beside the fields of the project. */
const CSV_TARGETS = [
  "key",
  "title",
  "type",
  "parent",
  "status",
  "priority",
  "assignees",
  "start",
  "due",
  "description",
];

/** What the mock keeps of a plan, as the shell does: what it was asked for and what it planned. */
type MockPlan = {
  workspace: string;
  path: string;
  project: string;
  mapping: string;
  version: number;
  rows: CsvImportRow_Serialize[];
  problems: CsvProblem_Serialize[];
};

/** Refuses a mapping the shell could not read, as Tauri does. */
function csvMapping(command: string, mapping: unknown): CsvPositionMapping[] {
  const readable =
    Array.isArray(mapping) &&
    mapping.every(
      (one: Record<string, unknown>) =>
        Object.keys(one).sort().join() === "column,position,target" &&
        Number.isInteger(one.position) &&
        (one.position as number) >= 0 &&
        typeof one.column === "string" &&
        typeof one.target === "string",
    );
  if (!readable) throw `invalid args \`mapping\` for command \`${command}\``;
  return mapping as CsvPositionMapping[];
}

/**
 * A much reduced `Core::plan_csv_import`: the columns by their names or as `mapping` says by
 * their place, with its problems of the header, of titles, types, statuses and dates.
 */
function planCsv(
  file: MockCsv,
  mapping: CsvPositionMapping[],
  fields: readonly FieldDef_Serialize[],
  statuses: readonly Status_Serialize[],
) {
  const fold = (text: string) => text.trim().toLowerCase();
  const problems: CsvProblem_Serialize[] = [];
  const headerProblem = (column: string | null, reason: string, fault?: CsvProblem_Serialize["fault"]) =>
    problems.push({ row: 1, column, reason, fault });
  const targetOf = (text: string) => {
    if (CSV_TARGETS.includes(fold(text))) return fold(text);
    const wanted = fold(text.replace(/^field:/i, ""));
    const found = fields.find((def) => def.id === wanted || fold(def.name) === wanted);
    return found ? `field:${found.id}` : null;
  };
  const nameOf = (target: string) =>
    fields.find((def) => `field:${def.id}` === target)?.name ?? target;

  const targets: (string | null)[] = file.header.map(() => null);
  const mapped = new Set<number>();
  const ignored = new Set<number>();
  for (const { position, column, target } of mapping) {
    if (position >= file.header.length) {
      headerProblem(column, `the file has no column at position ${position}`);
    } else if (fold(file.header[position]) !== fold(column)) {
      headerProblem(column, `the column at position ${position} is "${file.header[position]}", not "${column}"`);
    } else {
      mapped.add(position);
      const read = targetOf(target);
      if (target.trim() === "") ignored.add(position);
      else if (read === null) headerProblem(column, `"${target}" is no column the import sets`);
      else if (targets.includes(read)) headerProblem(column, `two columns are mapped to ${nameOf(read)}`);
      else targets[position] = read;
    }
  }
  const asked = new Set(targets);
  const named = new Set<string>();
  file.header.forEach((name, position) => {
    const read = mapped.has(position) ? null : targetOf(name);
    if (read === null || asked.has(read)) return;
    if (named.has(read)) headerProblem(name, `more than one column is ${nameOf(read)}; rename or remove one`);
    else targets[position] = read;
    named.add(read);
  });
  if (!targets.includes("title")) {
    const leftOut = file.header.find(
      (name, position) => ignored.has(position) && fold(name) === "title",
    );
    if (leftOut === undefined) headerProblem(null, "no column is the title", "no_title");
    else headerProblem(leftOut, "the import needs a title and this column is ignored", "title_ignored");
  }

  const rows = file.rows.map((cells, index) => {
    const row: CsvImportRow_Serialize = {
      row: index + 2,
      type: "task",
      title: "",
      parent: null,
      status: null,
      priority: null,
      assignees: [],
      start_date: null,
      due_date: null,
      fields: [],
      description: "",
    };
    targets.forEach((target, position) => {
      if (target === null) return;
      const cell = cells[position] ?? "";
      const problem = (reason: string) =>
        problems.push({ row: row.row, column: file.header[position], reason });
      if (target === "title") {
        row.title = cell;
        if (cell.trim() === "") problem("invalid: the title is empty");
      } else if (target === "type") {
        const kind = fold(cell) || "task";
        if (kind === "epic" || kind === "task" || kind === "subtask") row.type = kind;
        else problem(`"${cell}" is not epic, task or subtask`);
      } else if (target === "status" && cell.trim() !== "") {
        const status = statuses.find((one) => fold(one.name) === fold(cell));
        if (status) row.status = status.name;
        else problem(`no status of the project's workflow is named "${cell}"`);
      } else if (target === "priority" && cell.trim() !== "") {
        const priority = fold(cell);
        if (priority === "low" || priority === "medium" || priority === "high" || priority === "urgent") {
          row.priority = priority;
        } else problem(`"${cell.trim()}" is not low, medium, high or urgent`);
      } else if ((target === "start" || target === "due") && cell.trim() !== "") {
        if (!/^\d{4}-\d{2}-\d{2}$/.test(cell)) problem(`"${cell}" is not a date YYYY-MM-DD`);
        else if (target === "start") row.start_date = cell;
        else row.due_date = cell;
      } else if (target === "description") {
        row.description = cell;
      } else if (target.startsWith("field:") && cell !== "") {
        const id = target.slice("field:".length);
        row.fields.push({ field: id, name: nameOf(target), value: cell });
      }
    });
    return row;
  });
  problems.sort((a, b) => a.row - b.row);

  const columns: CsvImportColumn_Serialize[] = file.header.map((column, position) => {
    const target = targets[position];
    if (target?.startsWith("field:")) {
      return { column, kind: "field", target: nameOf(target), field: target.slice("field:".length) };
    }
    if (target !== null) return { column, kind: "fixed", target, field: null };
    return { column, kind: ignored.has(position) ? "ignored" : "unmapped", target: null, field: null };
  });
  return { columns, rows, problems };
}

/** The first rows and problems of a plan, with the totals, as the shell answers them. */
function csvPreview({
  columns,
  rows,
  problems,
}: ReturnType<typeof planCsv>): CsvImportPreview_Serialize {
  return {
    columns,
    rows: rows.slice(0, 10).map((values) => {
      const own = problems.filter((problem) => problem.row === values.row);
      return {
        values,
        problem_columns: [...new Set(own.flatMap((problem) => problem.column ?? []))],
        has_row_problem: own.some((problem) => problem.column === null),
      };
    }),
    row_total: rows.length,
    problems: problems.slice(0, 200),
    problem_total: problems.length,
  };
}

/** The answer of `workspace_info`. */
export function workspaceInfo(
  readOnly = false,
  workspace: { id: string; name: string } = { id: "w1", name: "My workspace" },
): WorkspaceInfo_Serialize {
  return {
    workspace: { ...workspace, schema_version: 2, audit },
    person: {
      id: PERSON,
      kind: "human",
      display_name: "Me",
      email: null,
      audit,
      tombstone: null,
    },
    read_only: readOnly,
  };
}

/**
 * A call the mock got. `payload` is what the call asks (`{ command }`, `{ query }`, `{ id }`, …);
 * `workspace` is the workspace a `core_execute` or `core_query` names, kept apart so that a test
 * of what was asked does not have to repeat which workspace it was asked in. It is `undefined`
 * for a call that names none (every other command) and `null` when the app named no workspace.
 */
export type Call = { command: string; payload: unknown; workspace?: string | null };

/** A command or query as the shell reads it: a tag, and the fields its variant has. */
type Tagged = { type: string } & Record<string, unknown>;

/**
 * What the mock knows of one field of a variant. The tables below are checked at compile time
 * against the generated serialized types (`Command_Serialize`, `Query_Serialize`): every field
 * of the type must be named and no other may be, so a field the core adds, renames or drops
 * fails to compile until the table follows. `true` is a field whose inside is not looked into (a
 * scalar, a free-form map), `each` an array, `fields` an object and `tagged` an enum read by its
 * `type`; a function gives the shape later, for a type that contains itself.
 */
type Shape<V> = Eager<NonNullable<V>> | (() => Shape<V>);
type Eager<N> = [N] extends [readonly (infer E)[]]
  ? { each: Shape<E> }
  : [N] extends [{ type: string }]
    ? { tagged: { [T in N["type"]]: Known<Extract<N, { type: T }>> } }
    : [N] extends [object]
      ? string extends keyof N
        ? true
        : { fields: Known<N> }
      : true;
/** The fields of `V`, leaving out the `never` ones that tell the variants of `Query` apart. */
type Known<V> = { [K in keyof V as [NonNullable<V[K]>] extends [never] ? never : K]-?: Shape<V[K]> };
type Spec = true | (() => Spec) | { each: Spec } | { fields: Fields } | { tagged: Record<string, Fields> };
type Fields = Record<string, Spec>;

type Variant<U extends { type: string }, T extends U["type"]> = Known<Extract<U, { type: T }>>;

const SORT_KEY: Shape<SortKey> = {
  tagged: {
    title: { type: true },
    status: { type: true },
    priority: { type: true },
    start_date: { type: true },
    due_date: { type: true },
    created_at: { type: true },
    updated_at: { type: true },
    deleted_at: { type: true },
    rank: { type: true },
    tree: { type: true },
    custom: { type: true, field: true },
  },
};
const DATE_FILTER: Shape<DateFilter> = {
  tagged: {
    before: { type: true, date: true },
    after: { type: true, date: true },
    between: { type: true, from: true, to: true },
    empty: { type: true },
  },
};
const CUSTOM_OP: Shape<CustomOp> = {
  tagged: {
    is_empty: { type: true },
    text: { type: true, op: true, value: true },
    number: { type: true, op: true, value: true },
    date: { type: true, date: DATE_FILTER },
    options: { type: true, options: { each: true } },
    people: { type: true, people: { each: true } },
    checkbox: { type: true, value: true },
  },
};
const PREDICATE: Shape<Predicate_Serialize> = {
  tagged: {
    title: { type: true, op: true, value: true },
    kind: { type: true, kinds: { each: true } },
    project: { type: true, projects: { each: true } },
    parent: { type: true, parent: true },
    status: { type: true, statuses: { each: true } },
    status_category: { type: true, categories: { each: true } },
    assignee: { type: true, people: { each: true } },
    unassigned: { type: true },
    priority: { type: true, priorities: { each: true } },
    no_priority: { type: true },
    start_date: { type: true, date: DATE_FILTER },
    due_date: { type: true, date: DATE_FILTER },
    deleted: { type: true, deleted: true },
    custom: { type: true, field: true, op: CUSTOM_OP },
  },
};
const FILTER: Shape<Filter_Serialize> = {
  tagged: {
    and: { type: true, value: { each: () => FILTER } },
    or: { type: true, value: { each: () => FILTER } },
    not: { type: true, value: () => FILTER },
    predicate: { type: true, value: PREDICATE },
  },
};
const VIEW_SCOPE: Shape<ViewScope> = {
  tagged: { workspace: { type: true }, project: { type: true, project: true } },
};
const GROUP_KEY: Shape<GroupKey> = {
  tagged: {
    status: { type: true },
    assignee: { type: true },
    priority: { type: true },
    kind: { type: true },
    parent: { type: true },
    custom: { type: true, field: true },
  },
};
const COLUMN_KEY: Shape<ColumnKey> = {
  tagged: {
    title: { type: true },
    key: { type: true },
    kind: { type: true },
    status: { type: true },
    assignees: { type: true },
    priority: { type: true },
    start_date: { type: true },
    due_date: { type: true },
    created_at: { type: true },
    updated_at: { type: true },
    custom: { type: true, field: true },
  },
};
const SORT_SPECS: Shape<{ key: SortKey; direction: "ascending" | "descending" }[]> = {
  each: { fields: { key: SORT_KEY, direction: true } },
};
const patchOf = <T>(value: Shape<T>): Shape<Patch<T>> =>
  ({
    tagged: { keep: { type: true }, set: { type: true, value }, clear: { type: true } },
  }) as unknown as Shape<Patch<T>>;
const PLACE: Shape<Place> = {
  tagged: { first: { type: true }, last: { type: true }, after: { type: true, value: true } },
};
const PATCH: Shape<Patch<string>> = {
  tagged: { keep: { type: true }, set: { type: true, value: true }, clear: { type: true } },
};

/** The commands the mock reads; a variant that is not here is one it does not answer. */
const COMMAND_FIELDS: {
  [T in
    | "create_project"
    | "rename_project"
    | "delete_project"
    | "restore_project"
    | "set_project_key_prefix"
    | "create_item"
    | "update_item"
    | "delete_item"
    | "restore_item"
    | "set_status"
    | "set_assignees"
    | "move_item"
    | "reorder_item"
    | "batch"
    | "rename_workspace"
    | "create_workflow"
    | "rename_workflow"
    | "add_status"
    | "rename_status"
    | "reorder_status"
    | "set_status_category"
    | "delete_status"
    | "set_transitions"
    | "set_project_workflow"
    | "create_field"
    | "rename_field"
    | "set_field_required"
    | "add_field_option"
    | "rename_field_option"
    | "reorder_field_option"
    | "delete_field_option"
    | "delete_field"
    | "restore_field"
    | "change_field_type"
    | "enable_field_for_project"
    | "disable_field_for_project"
    | "create_person"
    | "update_person"
    | "delete_person"
    | "restore_person"
    | "create_view"
    | "rename_view"
    | "update_view"
    | "reorder_view"
    | "delete_view"
    | "restore_view"
    | "add_dependency"
    | "remove_dependency"
    | "add_attachment"
    | "remove_attachment"]: Variant<Command_Serialize, T>;
} = {
  rename_workspace: { type: true, name: true },
  create_project: { type: true, name: true, key_prefix: true, workflow: true },
  rename_project: { type: true, id: true, name: true },
  delete_project: { type: true, id: true },
  restore_project: { type: true, id: true },
  set_project_key_prefix: { type: true, project: true, key_prefix: true },
  create_item: {
    type: true,
    kind: true,
    parent: true,
    title: true,
    place: PLACE,
    status: true,
    assignees: { each: true },
    start_date: true,
    due_date: true,
    priority: true,
    fields: true,
  },
  update_item: {
    type: true,
    id: true,
    title: true,
    start_date: PATCH,
    due_date: PATCH,
    priority: PATCH,
  },
  delete_item: { type: true, id: true },
  restore_item: { type: true, id: true },
  set_status: { type: true, id: true, status: true },
  set_assignees: { type: true, id: true, persons: { each: true } },
  move_item: { type: true, id: true, new_parent: true, place: PLACE },
  reorder_item: { type: true, id: true, between: { each: true } },
  // The commands inside are read one by one against this table (`read`).
  batch: { type: true, commands: { each: true } as unknown as Shape<Command_Serialize[]> },
  create_workflow: {
    type: true,
    name: true,
    statuses: { each: { fields: { name: true, category: true, color: true } } },
  },
  rename_workflow: { type: true, id: true, name: true },
  add_status: { type: true, workflow: true, name: true, category: true, color: true, after: true },
  rename_status: { type: true, status: true, name: true },
  reorder_status: { type: true, status: true, between: { each: true } },
  set_status_category: { type: true, status: true, category: true },
  delete_status: { type: true, status: true, move_items_to: true },
  set_transitions: { type: true, workflow: true, transitions: { each: { each: true } } },
  set_project_workflow: { type: true, project: true, workflow: true, mapping: true },
  create_field: { type: true, name: true, field_type: true, options: { each: true } },
  rename_field: { type: true, field: true, name: true },
  set_field_required: { type: true, field: true, required: true },
  add_field_option: { type: true, field: true, name: true, after: true },
  rename_field_option: { type: true, field: true, option: true, name: true },
  reorder_field_option: { type: true, field: true, option: true, between: { each: true } },
  delete_field_option: { type: true, field: true, option: true },
  delete_field: { type: true, field: true },
  restore_field: { type: true, field: true },
  change_field_type: { type: true, field: true, new_type: true },
  enable_field_for_project: { type: true, field: true, project: true },
  disable_field_for_project: { type: true, field: true, project: true },
  create_person: { type: true, kind: true, display_name: true, email: true },
  update_person: { type: true, id: true, display_name: true, email: true },
  delete_person: { type: true, id: true },
  restore_person: { type: true, id: true },
  create_view: {
    type: true,
    name: true,
    kind: true,
    scope: VIEW_SCOPE,
    filter: FILTER,
    sort: SORT_SPECS,
    group_by: GROUP_KEY,
    columns: { each: COLUMN_KEY },
  },
  rename_view: { type: true, id: true, name: true },
  update_view: {
    type: true,
    id: true,
    filter: patchOf(FILTER),
    sort: patchOf(SORT_SPECS),
    group_by: patchOf(GROUP_KEY),
    columns: patchOf({ each: COLUMN_KEY } as Shape<ColumnKey[]>),
  },
  reorder_view: { type: true, id: true, between: { each: true } },
  delete_view: { type: true, id: true },
  restore_view: { type: true, id: true },
  add_dependency: { type: true, from: true, to: true },
  remove_dependency: { type: true, from: true, to: true },
  add_attachment: { type: true, node: true, sha256: true, file_name: true, media_type: true },
  remove_attachment: { type: true, node: true, sha256: true },
};

/** The queries the mock reads; a variant that is not here is one it does not answer. */
const QUERY_FIELDS: {
  [T in
    | "list_projects"
    | "get_project"
    | "get_item"
    | "item_by_key"
    | "list_people"
    | "list_workflows"
    | "list_fields"
    | "items"
    | "search"
    | "markers"
    | "list_children"
    | "activity"
    | "list_views"
    | "get_view"
    | "list_dependencies"]: Variant<
    Query_Serialize,
    T
  >;
} = {
  list_projects: { type: true, include_deleted: true },
  get_project: { type: true, id: true },
  get_item: { type: true, id: true, include_deleted: true },
  item_by_key: { type: true, key: true, include_deleted: true },
  list_fields: { type: true, project: true, include_deleted: true },
  list_people: { type: true, include_deleted: true },
  list_workflows: { type: true, include_deleted: true },
  items: {
    type: true,
    filter: FILTER,
    sort: { each: { fields: { key: SORT_KEY, direction: true } } },
    page: { fields: { limit: true, offset: true } },
    include_deleted: true,
  },
  search: {
    type: true,
    text: true,
    filter: FILTER,
    page: { fields: { limit: true, offset: true } },
    include_deleted: true,
  },
  markers: { type: true, nodes: { each: true } },
  list_children: { type: true, parent: true, include_deleted: true },
  activity: { type: true, since: true, page: { fields: { limit: true, offset: true } } },
  list_views: { type: true, scope: true, include_deleted: true },
  get_view: { type: true, id: true },
  list_dependencies: { type: true, project: true, include_deleted: true },
};

/** The fields the core requires of a variant (the others are optional and default). */
const REQUIRED: Record<"command" | "query", Record<string, string[]>> = {
  command: {
    rename_workspace: ["name"],
    create_project: ["name", "key_prefix"],
    rename_project: ["id", "name"],
    delete_project: ["id"],
    restore_project: ["id"],
    set_project_key_prefix: ["project", "key_prefix"],
    create_item: ["kind", "parent", "title"],
    update_item: ["id"],
    delete_item: ["id"],
    restore_item: ["id"],
    set_status: ["id", "status"],
    set_assignees: ["id", "persons"],
    move_item: ["id", "new_parent"],
    reorder_item: ["id", "between"],
    batch: ["commands"],
    create_workflow: ["name", "statuses"],
    rename_workflow: ["id", "name"],
    add_status: ["workflow", "name", "category", "color"],
    rename_status: ["status", "name"],
    reorder_status: ["status", "between"],
    set_status_category: ["status", "category"],
    delete_status: ["status", "move_items_to"],
    set_transitions: ["workflow"],
    set_project_workflow: ["project", "workflow", "mapping"],
    create_field: ["name", "field_type"],
    rename_field: ["field", "name"],
    set_field_required: ["field", "required"],
    add_field_option: ["field", "name"],
    rename_field_option: ["field", "option", "name"],
    reorder_field_option: ["field", "option", "between"],
    delete_field_option: ["field", "option"],
    delete_field: ["field"],
    restore_field: ["field"],
    change_field_type: ["field", "new_type"],
    enable_field_for_project: ["field", "project"],
    disable_field_for_project: ["field", "project"],
    create_person: ["kind", "display_name"],
    update_person: ["id", "display_name"],
    delete_person: ["id"],
    restore_person: ["id"],
    create_view: ["name", "kind", "scope"],
    rename_view: ["id", "name"],
    update_view: ["id"],
    reorder_view: ["id", "between"],
    delete_view: ["id"],
    restore_view: ["id"],
    add_dependency: ["from", "to"],
    remove_dependency: ["from", "to"],
    add_attachment: ["node", "sha256", "file_name", "media_type"],
    remove_attachment: ["node", "sha256"],
  },
  query: {
    list_projects: [],
    get_project: ["id"],
    get_item: ["id"],
    item_by_key: ["key"],
    list_people: [],
    list_workflows: [],
    list_fields: [],
    items: [],
    search: ["text"],
    markers: [],
    list_children: ["parent"],
    activity: [],
    list_views: [],
    get_view: ["id"],
    list_dependencies: ["project"],
  },
};

const has = (object: object, key: string) => Object.hasOwn(object, key);

/**
 * The first key `given` has that `spec` does not, as the core words it: like the core, it looks
 * at every depth and in every array element, and an explicit `null` for a known field is fine. A
 * key whose value is `undefined` is not there, as JSON drops it.
 */
function unknownField(given: unknown, spec: Spec, path: string): string | null {
  if (typeof spec === "function") return unknownField(given, spec(), path);
  if (spec === true) return null;
  if ("each" in spec) {
    if (!Array.isArray(given)) return null;
    for (const [at, element] of given.entries()) {
      const found = unknownField(element, spec.each, `${path}[${at}]`);
      if (found) return found;
    }
    return null;
  }
  if (typeof given !== "object" || given === null || Array.isArray(given)) return null;
  const object = given as Record<string, unknown>;
  let fields: Fields;
  if ("fields" in spec) {
    fields = spec.fields;
  } else {
    if (typeof object.type !== "string") return "missing field `type`";
    if (!has(spec.tagged, object.type)) return `unknown variant \`${object.type}\``;
    fields = spec.tagged[object.type];
  }
  for (const [key, inner] of Object.entries(object)) {
    if (inner === undefined) continue;
    if (!has(fields, key)) return `unknown field \`${key}\`${path ? ` in \`${path}\`` : ""}`;
    const found = unknownField(inner, fields[key], path ? `${path}.${key}` : key);
    if (found) return found;
  }
  return null;
}

/**
 * Reads the command or query of a call as the shell does. Tauri rejects a call whose argument
 * does not deserialize with a plain string, and the core refuses a field its variant does not
 * have, at any depth.
 */
function read(argument: unknown, name: "command" | "query"): Tagged {
  const value = (argument as Record<string, unknown>)[name] as Tagged | undefined;
  const known: Record<string, Fields> = name === "command" ? COMMAND_FIELDS : QUERY_FIELDS;
  const required =
    value && typeof value.type === "string" && has(REQUIRED[name], value.type)
      ? REQUIRED[name][value.type]
      : undefined;
  if (!value || !required) {
    throw `invalid args \`${name}\` for command: unknown variant \`${String(value?.type)}\``;
  }
  const missing = required.filter((field) => !(field in value));
  if (missing.length > 0) {
    throw `invalid args \`${name}\` for command: missing field \`${missing[0]}\``;
  }
  const unknown = unknownField(value, { fields: known[value.type] }, "");
  if (unknown) throw `invalid args \`${name}\` for command: ${unknown}`;
  if (value.type === "batch" && Array.isArray(value.commands)) {
    for (const inner of value.commands) read({ command: inner }, "command");
  }
  return value;
}

/** The statuses a filter asks for through a `status` predicate, or `null` when it has none. */
function statusesOf(filter: Filter_Serialize | undefined): string[] | null {
  if (!filter) return null;
  if (filter.type === "predicate") {
    return filter.value.type === "status" ? filter.value.statuses : null;
  }
  if (filter.type === "not") return null;
  for (const inner of filter.value) {
    const found = statusesOf(inner);
    if (found) return found;
  }
  return null;
}

/** The projects a filter asks for through a `project` predicate, or `null` when it has none. */
function projectsOf(filter: Filter_Serialize | undefined): string[] | null {
  if (!filter) return null;
  if (filter.type === "predicate") {
    return filter.value.type === "project" ? filter.value.projects : null;
  }
  if (filter.type === "not") return null;
  for (const inner of filter.value) {
    const found = projectsOf(inner);
    if (found) return found;
  }
  return null;
}

/** What a filter asks for through a `deleted` predicate, or `null` when it has none. */
function deletedOf(filter: Filter_Serialize | undefined): boolean | null {
  if (!filter) return null;
  if (filter.type === "predicate") {
    return filter.value.type === "deleted" ? filter.value.deleted : null;
  }
  if (filter.type === "not") return null;
  for (const inner of filter.value) {
    const found = deletedOf(inner);
    if (found !== null) return found;
  }
  return null;
}

/** The page size the core uses when a query has none, and the one it refuses above (`crates/keel-domain/src/filter.rs`). */
const DEFAULT_PAGE_LIMIT = 100;
const MAX_PAGE_LIMIT = 1_000;

/** The limits of a search text, as the core words their refusals (`crates/keel-domain/src/filter.rs`). */
const MAX_SEARCH_TEXT_CHARS = 256;
const MAX_SEARCH_TERMS = 16;

/** The terms of a search text: the pieces between whitespace that hold a letter or a digit. */
function searchTerms(text: string): string[] {
  return text.split(/[\s\p{Cc}]+/u).filter((piece) => /[\p{L}\p{N}]/u.test(piece));
}

/**
 * Where the terms of a search match `text`, as the core reports it: the words (runs of letters,
 * digits and combining marks) that a term is the start of, in UTF-16 code units of `text`. The
 * core's index folds the accents of Latin letters and finds `foo-bar` as two words, which the mock
 * does not.
 */
function matchedWords(text: string, terms: string[]) {
  const ranges: { start: number; end: number }[] = [];
  for (const word of text.matchAll(/[\p{L}\p{N}\p{M}]+/gu)) {
    const lower = word[0].toLowerCase();
    if (terms.some((term) => lower.startsWith(term))) {
      ranges.push({ start: word.index, end: word.index + word[0].length });
    }
  }
  return ranges;
}

/** The statuses a filter leaves out through a `not` of a `status` predicate (a group of "no status"). */
function excludedStatusesOf(filter: Filter_Serialize | undefined): string[] {
  if (!filter || filter.type === "predicate") return [];
  if (filter.type === "not") {
    return filter.value.type === "predicate" && filter.value.value.type === "status"
      ? filter.value.value.statuses
      : [];
  }
  return filter.value.flatMap((inner) => excludedStatusesOf(inner));
}

/** The fixtures an item's markers are read from. */
export type MarkerWorld = {
  items: readonly Node_Serialize[];
  projects: readonly Node_Serialize[];
  fields: readonly FieldDef_Serialize[];
  /** The node an item is under in the tree. */
  parentOf: (id: string) => string;
  /** The project an item is in. */
  projectOf: (id: string) => string;
};

/** Which kind may be under which, as `allowed_parent` (`crates/keel-domain/src/hierarchy.rs`) has it. */
function allowedParent(child: NodeKind, parent: NodeKind) {
  return (
    (parent === "project" && (child === "epic" || child === "task")) ||
    (parent === "epic" && child === "task") ||
    (parent === "task" && child === "subtask")
  );
}

/** Whether a stored value counts for a required field: the mock's reading of `FieldValue::is_empty`. */
function hasFieldValue(raw: unknown) {
  return raw !== undefined && raw !== null && raw !== "" && !(Array.isArray(raw) && raw.length === 0);
}

const MOCK_DATE = /^[0-9]{4}-[0-9]{2}-[0-9]{2}$/;
const MOCK_URL = /^https?:\/\/[^\s/?#:@]+(:[0-9]+)?([/?#]\S*)?$/i;

/**
 * The fields of `item` whose stored value the mock does not read, as `ItemDetail.unreadable_fields`
 * answers it (`crates/keel-core/src/commands/item.rs`, by `read_value` of `keel-domain`): the
 * stored form must be `{type, value}` with the type of the field's definition and a payload of
 * that type, a select's options must be ones the definition has had (and a multi select's
 * distinct), a date `YYYY-MM-DD` and a URL absolute `http` or `https`. It is a coarser copy of the
 * core's rule and can drift from it: it does not check that a date exists, that an option or
 * person ID has the core's form, or that a URL has a host and port of the core's form (a bracketed
 * IPv6 host is refused here and read by the core, `http://example.com:` is refused in both). A
 * test that depends on one of those sets the answer by hand.
 */
export function unreadableFields(item: Node_Serialize, fields: readonly FieldDef_Serialize[]): string[] {
  const unreadable: string[] = [];
  for (const [id, raw] of Object.entries(item.field_values)) {
    const def = fields.find((candidate) => candidate.id === id);
    if (!def || raw === null || raw === undefined) continue;
    if (!mockReads(def, raw)) unreadable.push(id);
  }
  return unreadable.sort();
}

function mockReads(def: FieldDef_Serialize, raw: unknown): boolean {
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) return false;
  const stored = raw as Record<string, unknown>;
  if (Object.keys(stored).length !== 2 || stored.type !== def.field_type) return false;
  const payload = stored.value;
  const known = (option: unknown) => def.options.some((candidate) => candidate.id === option);
  switch (def.field_type) {
    case "text":
    case "person":
      return typeof payload === "string";
    case "number":
      return typeof payload === "number";
    case "checkbox":
      return typeof payload === "boolean";
    case "date":
      return typeof payload === "string" && MOCK_DATE.test(payload);
    case "url":
      return typeof payload === "string" && MOCK_URL.test(payload);
    case "single_select":
      return known(payload);
    case "multi_select":
      return (
        Array.isArray(payload) &&
        payload.every((option, at) => known(option) && !payload.slice(0, at).includes(option))
      );
    default:
      return false;
  }
}

/**
 * The markers on the items `nodes` names, as the core reads them for a list of nodes
 * (`crates/keel-core/src/normalize/check.rs`), in the order of `nodes`: `misplaced` when the kind
 * of the item does not fit the node it is shown under (its parent, or the nearest live ancestor
 * when the parent is deleted), `incomplete` with the live required fields enabled for its project
 * that it has no value for, in field ID order. A node the world does not hold, and a deleted one,
 * has none.
 */
export function itemMarkers(world: MarkerWorld, nodes: readonly string[]): Marker[] {
  const found: Marker[] = [];
  const byId = (id: string) =>
    world.items.find((candidate) => candidate.id === id) ??
    world.projects.find((candidate) => candidate.id === id);
  for (const id of nodes) {
    const item = world.items.find((candidate) => candidate.id === id);
    if (!item || item.tombstone) continue;
    let shown = byId(world.parentOf(id));
    while (shown && shown.tombstone && shown.kind !== "project") shown = byId(world.parentOf(shown.id));
    if (shown && !allowedParent(item.kind, shown.kind)) found.push({ type: "misplaced", node: id });
    const project = world.projects.find((candidate) => candidate.id === world.projectOf(id));
    const missing = (project?.enabled_fields ?? [])
      .filter((fieldId) => {
        const def = world.fields.find((candidate) => candidate.id === fieldId);
        return def !== undefined && !def.tombstone && def.required && !hasFieldValue(item.field_values[fieldId]);
      })
      .sort();
    if (missing.length > 0) found.push({ type: "incomplete", item: id, fields: missing });
  }
  return found;
}

/** Makes a call fail the way the shell does: it rejects with the serialized error, an object. */
export function refuse(error: CommandError) {
  return () => {
    throw error;
  };
}

/** The refusal of a command that breaks a rule, with the core's text (it starts with `invalid: `). */
function refusal(message: string): CommandError {
  return { kind: "validation", message };
}

/** What `SavedView::validate` says of a sort by `deleted_at`: a view never lists deleted items. */
const SORT_BY_DELETION =
  "invalid: a saved view cannot sort by the time of deletion, because it never lists deleted items";

/** Whether a view's sort names the time of deletion, which a saved view cannot sort by. */
const sortsByDeletion = (sort: SavedView_Serialize["sort"] | undefined) =>
  (sort ?? []).some((spec) => spec.key.type === "deleted_at");

/** What `SavedView::validate` says of a sort by `tree`: the list offers no such order. */
const SORT_BY_TREE =
  "invalid: a saved view cannot sort by the place in the tree, because the list offers no such order";

/** Whether a view's sort names the place in the tree, which a saved view cannot sort by. */
const sortsByTree = (sort: SavedView_Serialize["sort"] | undefined) =>
  (sort ?? []).some((spec) => spec.key.type === "tree");

const MAX_EMAIL_CHARS = 254;

/** The core's light email rule (`Person::validate_email`): one `@` with text on both sides, no whitespace. */
function emailRefusal(email: string | null | undefined): CommandError | null {
  if (email === null || email === undefined) return null;
  const [local, domain, ...rest] = email.split("@");
  if (local && domain && rest.length === 0 && !/\s/u.test(email) && [...email].length <= MAX_EMAIL_CHARS) {
    return null;
  }
  return refusal(
    `invalid: the email ${JSON.stringify(email.slice(0, MAX_EMAIL_CHARS + 1))} is not valid: it needs text before and after one @, no whitespace, and at most ${MAX_EMAIL_CHARS} characters`,
  );
}

function notFound(entity: string, id: string): CommandError {
  return { kind: "not_found", entity, id, message: `${entity} ${id} not found` };
}

/** What a value is after `patch`: `keep` (or no patch) leaves it, `set` and `clear` replace it. */
function patchedValue(patch: Patch<string> | undefined, old: string | null): string | null {
  return patch?.type === "set" ? patch.value : patch?.type === "clear" ? null : old;
}

/** The patch that gives a value that held `old` and was set to `now` its old value back (`undo_patch` of the core), and none for one that stays. */
function undoPatch(old: string | null, now: string | null): Patch<string> {
  if (old === now) return { type: "keep" };
  return old === null ? { type: "clear" } : { type: "set", value: old };
}

/** The largest number of an item key (`u32`). */
const MAX_ITEM_NUMBER = 4_294_967_295;
/** The most ancestors the core climbs to place a node; more than any tree holds. */
const MAX_PLACEMENT_STEPS = 4_096;

/** The core's order of two entities created at the same time or not: by creation time, then by ID. */
function byCreation(a: { id: string; audit: { created_at: number } }, b: { id: string; audit: { created_at: number } }) {
  return a.audit.created_at - b.audit.created_at || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0);
}

const sameScope = (a: ViewScope, b: ViewScope) =>
  a.type === b.type && (a.type === "workspace" || (b.type === "project" && a.project === b.project));

/** The core's order of views: by rank, then by ID. */
function byRank(a: SavedView_Serialize, b: SavedView_Serialize) {
  return Number(a.rank) - Number(b.rank) || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0);
}

/** What the core answers after a command that wrote `changed`, with the command that undoes it, if any. */
function executed(
  version: number,
  changed: ChangedEntity[],
  inverse: Command_Serialize | null = null,
): Executed_Serialize {
  return {
    command_id: `c${version}`,
    change: changed.length > 0 ? { peer: "1", counter: version } : null,
    version: version.toString(16).padStart(2, "0"),
    created: changed,
    changed,
    inverse,
  };
}

/** How a call of `writeFails` answers after it has written. */
export type WriteFailure = "recovered" | "unknown" | "unknown_closed";

/** What a write of the mock says failed. */
export const WRITE_FAILURE = "0.seg: an injected failure";

/** The file commands of the shell, which have to name the workspace they are meant for. */
const NAMES_WORKSPACE = new Set([
  "export_json",
  "export_csv",
  "workspace_backup",
  "attachment_add",
  "attachment_open",
  "attachment_save",
  "attachment_missing",
]);

/** The endings `attachment_open` hands to the system (design guide 6.5). */
const OPENED_TYPES = new Set(
  (
    "csv docx json log md odp ods odt pdf pptx rtf tsv txt xlsx " +
    "bmp gif heic jpeg jpg png tif tiff webp " +
    "flac m4a mp3 ogg wav avi m4v mkv mov mp4 webm 7z zip"
  ).split(" "),
);

/** The largest file the core attaches (`MAX_ATTACHMENT_BYTES`). */
export const MAX_ATTACHMENT_BYTES = 100 * 1024 * 1024;

/** A stand-in for the SHA-256 of a file's content: 64 hex digits that differ with `text`. */
export function contentHash(text: string): string {
  const bytes = new TextEncoder().encode(text);
  return Array.from({ length: 32 }, (_, at) =>
    bytes.reduce((sum, byte, index) => (sum * 31 + byte + at + index) % 256, at).toString(16).padStart(2, "0"),
  ).join("");
}

/**
 * Installs `mockIPC` with an in-memory stand-in for the shell: `core_query` and `core_execute`
 * answer from `projects` and `items`, and a command that wrote something sends `core-changed`
 * with the entities it wrote, as the shell does. Install it after `clearMocks()` of the previous
 * test and before rendering. With `readOnly` the workspace is read-only as the shell's is when a
 * newer Keel wrote it: `workspace_info` says so and every `core_execute` is refused as `read_only`.
 * `damagedSnapshot`, given with `readOnly`, is the notice `workspace_info` carries for a workspace
 * opened past a damaged snapshot.
 */
export function installMockCore(options: { readOnly?: boolean; damagedSnapshot?: string } = {}) {
  resetWorkspaceReadOnly();
  // The detail panel listens for dropped files, which the webview API reads its own label for.
  mockWindows("main");
  const calls: Call[] = [];
  let version = 0;
  const state = {
    /** The fixtures `list_projects` answers from and `create_project` adds to. */
    projects: [] as Node_Serialize[],
    /** The fixtures `items` answers from (the page asked for) and `create_item` and `update_item` change. */
    items: [] as Node_Serialize[],
    /** The entries `activity` answers from, in any order: the answer orders and pages them as the core does. */
    activity: [] as HistoryEntry_Serialize[],
    /** The fixtures `list_people` answers from. */
    people: [] as Person_Serialize[],
    /** The fixtures `list_workflows` answers from. */
    workflows: [] as Workflow_Serialize[],
    /** The fixtures `list_fields` answers from, whatever project it asks about. */
    fields: [] as FieldDef_Serialize[],
    /** The saved views `list_views` and `get_view` answer from and the view commands change. */
    views: [] as SavedView_Serialize[],
    /** The dependencies `list_dependencies` answers from and `add_dependency` and `remove_dependency` change. */
    dependencies: [] as Dependency_Serialize[],
    /** The values the next `change_field_type` that changes the type reports as cleared. */
    droppedValues: [] as DroppedValue[],
    /** The project `get_item` answers an item with, by item ID; the first project when not set. */
    itemProjects: new Map<string, string>(),
    /** The status an item is shown with when that is not its stored one, by item ID. */
    shownStatus: new Map<string, string | null>(),
    /**
     * The node an item is under, by item ID. `list_children` and `delete_item` read the tree from
     * it, and `create_item` and `move_item` write it; `get_item` answers the item's project for
     * an item that is not here.
     */
    parents: new Map<string, string>(),
    /** The time `delete_item` stamps its tombstones with. */
    now: 1_700_000_000_000,
    /** The match count the `items` answers report instead of the number of rows. */
    itemsTotal: null as number | null,
    /** The match count the `search` answers report instead of the number of rows. */
    searchTotal: null as number | null,
    /** The descriptions a `search` looks in beside the titles, by item ID; an item without one has none. */
    descriptions: new Map<string, string>(),
    /**
     * What the next call answers instead, once, by command name; `core_query` and `core_execute`
     * are told apart by the type of the query or command (`core_query:items`).
     */
    failNext: new Map<string, () => never>(),
    /**
     * A call waits here after the workspace it names was judged and before it does its work,
     * keyed like `failNext`. It acts on the workspace that was open when it was judged, even if
     * another is open when the gate lets it go on. Its failure, the closed-workspace refusal and
     * the read-only refusal come after the wait.
     */
    gates: new Map<string, Promise<void>>(),
    /**
     * A call waits here before the shell has run it, keyed like `failNext`: it is sent and has not
     * reached the shell's task yet, so the workspace it names is judged after the wait, against
     * the workspace that is open then. A call that a gate holds has been judged already and has
     * done nothing yet.
     */
    queued: new Map<string, Promise<void>>(),
    /**
     * A call waits here after it has done its work and sent its events, and before it answers,
     * keyed like `failNext`: what it changed can be read while its answer is still on the way.
     */
    lateAnswers: new Map<string, Promise<void>>(),
    /** The answer of the next `list_projects` of another kind, once. */
    wrongAnswer: null as QueryResult_Serialize | null,
    /**
     * Starting failed with this error. As in the shell, it answers every `workspace_info` until
     * one asks to retry after the cause is gone (`startupFixed`).
     */
    startupError: null as CommandError | null,
    startupFixed: false,
    /**
     * The open workspace was closed by a failure. As in the shell, every `core_query` and
     * `core_execute` answers `workspace_closed` and `workspace_info` answers a storage error,
     * until one asks to retry: that opens the workspace again, or fails with `reopenError`.
     */
    closed: false,
    reopenError: null as CommandError | null,
    /** The workspaces of the data folder, as `workspaces_list` answers them. */
    workspaces: [
      {
        id: "w1",
        dir: "C:\\data\\workspaces\\w1",
        name: "My workspace",
        read_only: false,
        problem: null,
      },
    ] as WorkspaceSummary_Serialize[],
    /**
     * The files `attachment_add` reads, by path. A path that is not listed is a file of 1,200 bytes
     * whose content is its name.
     */
    files: new Map<string, { size: number; content: string }>(),
    /** The hashes of contents the attachment store no longer holds. */
    missingContent: new Set<string>(),
    /** The ID of the workspace that is open: `workspace_info` and `workspace_current` answer for it. */
    openWorkspaceId: "w1",
    /** The synced folder `data_dir_hazard` reports, or `null` for none. */
    dataDirHazard: null as SyncedFolder | null,
    /** The file the save dialog answers with, or `null` for a dialog that is closed without one. */
    savePath: "D:\\Backups\\home.keelbackup" as string | null,
    /**
     * The file the open dialog answers with, the files for a dialog that takes several, or `null`
     * for a dialog that is closed without one.
     */
    openPath: "D:\\Backups\\home.keelbackup" as string | string[] | null,
    /** The folder `backups_folder` answers with, or `null` while Keel has written no backup. */
    backupsFolder: null as string | null,
    /** What `workspace_backup` reports beside the path, where it is not a plain backup. */
    backupReport: {} as Partial<WorkspaceBackup>,
    /** The files `workspace_restore` takes as backups, by path; any other is refused. */
    backupFiles: new Map<string, MockBackup>(),
    /** The IDs of the workspaces another program has open, whose folder cannot be set aside. */
    heldElsewhere: new Set<string>(),
    /** The files `import_csv_plan` can read, by path; any other cannot be read. */
    csvFiles: new Map<string, MockCsv>(),
    /** The plan the shell keeps for `import_csv_apply`. */
    importPlan: null as MockPlan | null,
    /**
     * The next `import_csv_apply` writes the tasks and its write fails: `recovered` is the answer
     * when the workspace read again holds them, `unknown` when that cannot be told.
     */
    importWriteFails: null as "recovered" | "unknown" | null,
    /**
     * The write of the next call, keyed like `failNext`, does its work and then reports that it
     * failed, as the shell answers it: `recovered` with what was executed, `unknown` when it
     * cannot be told whether it was written, `unknown_closed` when that closed the workspace as
     * well. For the calls that write: `core_execute`, `attachment_add` and, for `unknown_closed`
     * only, `import_csv_apply` (`importWriteFails` has its other two).
     */
    writeFails: new Map<string, WriteFailure>(),
  };

  /**
   * The duplicate markers of the fixtures, as the core derives them (`crates/keel-domain/src/normalize.rs`):
   * of two live projects with a prefix, the later by creation is marked; of two live statuses of a
   * workflow or two live fields whose names are equal ignoring case and surrounding spaces, the later one
   * (by rank for statuses, by creation for fields). The earlier one is not marked. A live workflow with
   * no live status of the category `todo`, or none of `done`, has a `missing_category` marker for each
   * (`todo` first).
   */
  function duplicateMarkers(): Marker[] {
    const found: Marker[] = [];
    const prefixes = new Set<string>();
    for (const project of state.projects.filter((candidate) => !candidate.tombstone).sort(byCreation)) {
      if (prefixes.has(project.key)) found.push({ type: "duplicate_prefix", project: project.id });
      prefixes.add(project.key);
    }
    const nameKey = (name: string) => name.trim().toLowerCase();
    for (const owner of state.workflows.filter((candidate) => !candidate.tombstone)) {
      const names = new Set<string>();
      const live = owner.statuses
        .filter((status) => !status.tombstone)
        .sort((a, b) => (a.rank < b.rank ? -1 : a.rank > b.rank ? 1 : a.id < b.id ? -1 : 1));
      for (const status of live) {
        if (names.has(nameKey(status.name))) {
          found.push({ type: "duplicate_name", entity: { type: "status", workflow: owner.id, status: status.id } });
        }
        names.add(nameKey(status.name));
      }
    }
    for (const owner of state.workflows.filter((candidate) => !candidate.tombstone)) {
      for (const category of ["todo", "done"] as const) {
        if (!owner.statuses.some((status) => !status.tombstone && status.category === category)) {
          found.push({ type: "missing_category", workflow: owner.id, category });
        }
      }
    }
    const fieldNames = new Set<string>();
    for (const candidate of state.fields.filter((entry) => !entry.tombstone).sort(byCreation)) {
      if (fieldNames.has(nameKey(candidate.name))) {
        found.push({ type: "duplicate_name", entity: { type: "field", field: candidate.id } });
      }
      fieldNames.add(nameKey(candidate.name));
    }
    return found;
  }

  const openWorkspace = () =>
    state.workspaces.find((workspace) => workspace.id === state.openWorkspaceId) as WorkspaceSummary_Serialize;

  /** A workspace as the shell lists one: `damagedSnapshot` is the notice of the first one, `w1`. */
  const listed = (workspace: WorkspaceSummary_Serialize): WorkspaceSummary_Serialize =>
    options.damagedSnapshot && workspace.id === "w1"
      ? { ...workspace, read_only: true, damaged_snapshot: options.damagedSnapshot }
      : workspace;

  /** What `workspace_info` gives for the open workspace, and `workspace_open` for the one it opens. */
  const infoOf = (id: string, workspace: WorkspaceSummary_Serialize): WorkspaceInfo_Serialize => {
    const info = workspaceInfo(isReadOnly(workspace), { id, name: workspace.name ?? "" });
    const notice = listed(workspace).damaged_snapshot;
    return notice ? { ...info, damaged_snapshot: notice } : info;
  };

  /** Whether the workspace reads as read-only: it is, or the mock was installed with `readOnly`. */
  const isReadOnly = (workspace: WorkspaceSummary_Serialize) => options.readOnly === true || workspace.read_only;

  /** The project an item is in: the one set in `itemProjects`, else the first project. */
  const projectOf = (id: string) => state.itemProjects.get(id) ?? state.projects[0]?.id ?? "";
  /** The project of a node: a project is its own. */
  const projectOfNode = (id: string) =>
    state.projects.some((project) => project.id === id) ? id : projectOf(id);
  /** The node an item is under: the one set in `parents`, else its project. */
  const parentOf = (id: string) => state.parents.get(id) ?? projectOf(id);
  /**
   * The IDs of the items as the core walks the tree for the `tree` sort key: depth-first from each
   * project, siblings in the order of the fixtures. Without deleted items, a live item under a
   * deleted one comes after the own children of its nearest live ancestor, by rank and then ID;
   * with them, every item is walked under its parent.
   */
  const treeOrder = (includeDeleted: boolean): string[] => {
    const deleted = (id: string) => state.items.some((item) => item.id === id && item.tombstone);
    const byRank = (a: Node_Serialize, b: Node_Serialize) =>
      Number(a.rank) - Number(b.rank) || a.id.localeCompare(b.id);
    const shownUnder = (item: Node_Serialize) => {
      let above = parentOf(item.id);
      while (!includeDeleted && deleted(above)) above = parentOf(above);
      return above;
    };
    const listed = state.items.filter((item) => includeDeleted || !item.tombstone);
    const found: string[] = [];
    const walk = (parent: string) => {
      const below = listed.filter((item) => shownUnder(item) === parent);
      const own = below.filter((item) => parentOf(item.id) === parent);
      const adopted = below.filter((item) => parentOf(item.id) !== parent).sort(byRank);
      for (const item of [...own, ...adopted]) {
        found.push(item.id);
        walk(item.id);
      }
    };
    for (const project of state.projects) walk(project.id);
    return found;
  };
  /**
   * Stamps an edit of an item: the core raises `audit.updated_at` of an item whose stored value a
   * command changes. Moves, reorders, deletions and restores are changes of position or lifetime,
   * not edits, and leave it alone.
   */
  const stamp = (item: Node_Serialize) => {
    item.audit = { ...item.audit, updated_at: item.audit.updated_at + 1 };
  };

  /** The live view the core edits for a command that names `id`: not found, or deleted, is refused. */
  function editableView(id: string): SavedView_Serialize {
    const found = state.views.find((candidate) => candidate.id === id);
    if (!found) throw notFound("view", id);
    if (found.tombstone) throw refusal(`invalid: view ${id} is deleted`);
    return found;
  }
  /** The core raises `audit.updated_at` of a view that a command changes. */
  const stampView = (target: SavedView_Serialize) => {
    target.audit = { ...target.audit, updated_at: target.audit.updated_at + 1 };
  };

  /** A live item that is shown somewhere: not deleted, and not below a deleted project. */
  const shownItem = (id: string) => {
    const found = state.items.find((candidate) => candidate.id === id);
    if (!found || found.tombstone) return false;
    return !state.projects.find((candidate) => candidate.id === projectOf(id))?.tombstone;
  };

  /** One end of a dependency to add, as `end_of` of the core reads it: a project is returned, for `check_ends` to refuse. */
  function dependencyEnd(id: string): { id: string; kind: NodeKind; project: string } {
    if (state.projects.some((project) => project.id === id)) return { id, kind: "project", project: id };
    const found = state.items.find((candidate) => candidate.id === id);
    if (!found) throw { kind: "not_found", entity: "item", id, message: `item ${id} does not exist` } satisfies CommandError;
    if (found.tombstone) throw refusal(`invalid: item ${id} is deleted`);
    if (!shownItem(id)) {
      throw refusal(`invalid: ${id} is hidden: its ancestor ${projectOf(id)} is deleted`);
    }
    return { id, kind: found.kind, project: projectOf(id) };
  }

  /** Whether the live dependencies between shown items lead from `start` to `goal`. */
  function leadsTo(start: string, goal: string): boolean {
    const seen = new Set([start]);
    const pending = [start];
    while (pending.length > 0) {
      const at = pending.pop() as string;
      for (const row of state.dependencies) {
        if (row.tombstone || row.from !== at) continue;
        if (row.to === goal) return true;
        if (seen.has(row.to)) continue;
        seen.add(row.to);
        if (shownItem(row.to)) pending.push(row.to);
      }
    }
    return false;
  }

  /** The rules of `AddDependency`, in the core's order and with its texts (`crates/keel-core/src/commands/dependency.rs`). */
  function checkAddDependency(from: string, to: string): void {
    const predecessor = dependencyEnd(from);
    const successor = dependencyEnd(to);
    if (from === to) throw refusal("invalid: an item cannot depend on itself");
    for (const end of [predecessor, successor]) {
      if (end.kind === "project") {
        throw refusal(
          `invalid: ${end.id} is a project; only an epic, a task or a subtask can be an end of a dependency`,
        );
      }
    }
    if (predecessor.project !== successor.project) {
      throw refusal(`invalid: the ends are in different projects (${predecessor.project} and ${successor.project})`);
    }
    if (state.dependencies.some((row) => !row.tombstone && row.from === from && row.to === to)) {
      throw refusal(`invalid: ${from} already has a dependency to ${to}`);
    }
    if (leadsTo(to, from)) {
      throw refusal(`invalid: a dependency from ${from} to ${to} would close a cycle: ${to} already leads to ${from}`);
    }
  }

  /** Whether `AddDependency` of the pair would be accepted in the state as it is now. */
  function mayAddDependency(from: string, to: string): boolean {
    try {
      checkAddDependency(from, to);
      return true;
    } catch {
      return false;
    }
  }

  /**
   * The rows `ListDependencies` answers for `project`: the dependencies whose ends are in it, oldest
   * first; a deleted one, one with an end that is not a shown item, and the later of two live rows
   * of one pair are left out unless `includeDeleted` (the later of two live rows never is). The state
   * is read from the dates: `kept` when the successor starts on a day after the predecessor is
   * due, `violated` when on or before it, `unscheduled` when a date or an end is missing.
   */
  function dependencyRows(project: string, includeDeleted: boolean): DependencyRow_Serialize[] {
    const itemOf = (id: string) => state.items.find((candidate) => candidate.id === id) ?? null;
    const ordered = [...state.dependencies].sort(
      (a, b) => a.created_at - b.created_at || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0),
    );
    const listedPairs = new Set<string>();
    const rows: DependencyRow_Serialize[] = [];
    for (const dependency of ordered) {
      const predecessor = itemOf(dependency.from);
      const successor = itemOf(dependency.to);
      const inProject = (id: string, found: Node_Serialize | null) =>
        found !== null ? projectOf(id) === project : id === project;
      if (!inProject(dependency.from, predecessor) || !inProject(dependency.to, successor)) continue;
      const pair = `${dependency.from}>${dependency.to}`;
      if (!dependency.tombstone) {
        if (listedPairs.has(pair)) continue;
        listedPairs.add(pair);
      }
      const hidden = dependency.tombstone !== null || !shownItem(dependency.from) || !shownItem(dependency.to);
      if (hidden && !includeDeleted) continue;
      const due = predecessor?.due_date ?? null;
      const start = successor?.start_date ?? null;
      rows.push({
        dependency,
        predecessor,
        successor,
        state: due === null || start === null ? "unscheduled" : start > due ? "kept" : "violated",
      });
    }
    return rows;
  }

  /** `workspace_restore`: it writes nothing unless the whole restore goes through. */
  function restoreBackup({
    path,
    setAsideExisting,
  }: {
    path: string;
    setAsideExisting: boolean;
  }): WorkspaceRestore_Serialize {
    const backup = state.backupFiles.get(path);
    if (!backup) {
      throw {
        kind: "validation",
        message: `invalid: ${path} is not a backup Keel can use: it is not a zip archive`,
      } satisfies CommandError;
    }
    const existing = state.workspaces.filter((workspace) => workspace.id === backup.id);
    const folders = existing.map((workspace) => workspace.dir);
    if (existing.length > 0) {
      if (!setAsideExisting) return { outcome: "exists", name: backup.name, folders };
      if (state.heldElsewhere.has(backup.id)) {
        return {
          outcome: "in_use",
          message: `invalid: a process has ${folders[0]} open; close it and restore again`,
        };
      }
    }
    for (const workspace of existing) state.workspaces.splice(state.workspaces.indexOf(workspace), 1);
    state.workspaces.push({
      id: backup.id,
      dir: `C:\\data\\workspaces\\${backup.id}-restored`,
      name: backup.name,
      read_only: backup.readOnly === true,
      problem: null,
    });
    return {
      outcome: "restored",
      workspace: backup.id,
      name: backup.name,
      read_only: backup.readOnly === true,
      attachments_in_backup: backup.attachmentsInBackup !== false,
      set_aside: existing.map((_, index) => `C:\\data\\replaced\\${backup.id}-${index + 1}`),
    };
  }

  /** Refuses a CSV command as the shell does when it has no workspace to run it on. */
  function csvSession(): void {
    if (state.startupError) throw state.startupError;
    if (state.closed) {
      throw {
        kind: "workspace_closed",
        message: "the workspace was closed after a failed write and could not be opened again",
        outcome_unknown: false,
      } satisfies CommandError;
    }
  }

  /** `import_csv_plan`: the plan before is dropped, also when this one fails. */
  function importPlan(payload: unknown): CsvImportPreview_Serialize {
    const { path, project, mapping } = payload as { path: string; project: string; mapping: unknown };
    const read = csvMapping("import_csv_plan", mapping);
    csvSession();
    state.importPlan = null;
    const file = state.csvFiles.get(path);
    if (!file) {
      throw {
        kind: "storage",
        message: `cannot read ${path}: The system cannot find the file specified. (os error 2)`,
      } satisfies CommandError;
    }
    const found = state.projects.find((candidate) => candidate.id === project);
    if (!found) throw notFound("project", project);
    if (found.tombstone) throw refusal(`invalid: project ${project} is deleted`);
    const statuses =
      state.workflows.find((candidate) => candidate.id === found.workflow)?.statuses ?? [];
    const plan = planCsv(file, read, state.fields, statuses);
    state.importPlan = {
      workspace: state.openWorkspaceId,
      path,
      project,
      mapping: JSON.stringify(read),
      version,
      rows: plan.rows,
      problems: plan.problems,
    };
    return csvPreview(plan);
  }

  /** `import_csv_apply`: it runs the kept plan only, once, and only on the state it was made on. */
  async function importApply(
    payload: unknown,
    readOnly: boolean,
  ): Promise<CsvImportOutcome_Serialize> {
    const { path, project, mapping } = payload as { path: string; project: string; mapping: unknown };
    const read = JSON.stringify(csvMapping("import_csv_apply", mapping));
    csvSession();
    const kept = state.importPlan;
    if (
      !kept ||
      kept.workspace !== state.openWorkspaceId ||
      kept.path !== path ||
      kept.project !== project ||
      kept.mapping !== read
    ) {
      throw {
        kind: "conflict",
        message:
          "conflict: there is no preview of this file with these columns any more, so nothing is imported; check the file again",
      } satisfies CommandError;
    }
    state.importPlan = null;
    if (kept.problems.length > 0) {
      throw refusal(`invalid: the import has ${kept.problems.length} problem(s), so nothing is imported`);
    }
    if (readOnly) {
      throw {
        kind: "read_only",
        doc_version: 9,
        supported: 2,
        message: "the document has schema version 9; this Keel supports up to 2 and opens it read-only",
      } satisfies CommandError;
    }
    if (kept.version !== version) {
      throw {
        kind: "conflict",
        message:
          "conflict: the workspace changed since the import was planned, so nothing is imported; plan it again",
      } satisfies CommandError;
    }
    const created = kept.rows.map((row, index) => {
      const id = `imported-${version}-${index}`;
      state.items.push({
        ...node(id, row.type, `IMP-${state.items.length + 1}`, row.title),
        priority: row.priority,
        start_date: row.start_date,
        due_date: row.due_date,
      });
      state.itemProjects.set(id, project);
      return id;
    });
    const answer = await sendChange(
      created.map((id) => ({ type: "item", id })),
      { type: "batch", commands: [...created].reverse().map((id) => ({ type: "delete_item", id })) },
    );
    const fails = state.importWriteFails;
    state.importWriteFails = null;
    if (fails === "unknown") {
      return {
        outcome: "unknown",
        message:
          "storage: an injected failure; it is not known whether the command was written: read the workspace before repeating it (open it again first when it is closed)",
      };
    }
    return {
      outcome: "imported",
      tasks: created.length,
      executed: answer,
      failure: fails === "recovered" ? "0.seg: an injected failure" : null,
    };
  }

  mockIPC(
    async (command, payload) => {
      // The answer crosses the IPC boundary as JSON: a client never gets the fixtures themselves.
      const answer = JSON.parse(JSON.stringify((await respond(command, payload)) ?? null));
      const tagged = command === "core_execute" || command === "core_query";
      const type = tagged ? read(payload, command === "core_execute" ? "command" : "query").type : "";
      await state.lateAnswers.get(tagged ? `${command}:${type}` : command);
      failWrite(command, payload, answer);
      return answer;
    },
    { shouldMockEvents: true },
  );

  /** Throws what `writeFails` asks of the call that has just done its work, once. */
  function failWrite(command: string, payload: unknown, executed: Executed_Serialize): void {
    const key = command === "core_execute" ? `${command}:${read(payload, "command").type}` : command;
    const fails = state.writeFails.get(key);
    if (!fails) return;
    state.writeFails.delete(key);
    if (fails === "recovered") {
      throw { kind: "recovered", message: WRITE_FAILURE, executed };
    }
    const message = `storage: ${WRITE_FAILURE}; it is not known whether the command was written: read the workspace before repeating it (open it again first when it is closed)`;
    if (fails === "unknown") {
      throw { kind: "outcome_unknown", message } satisfies CommandError;
    }
    state.closed = true;
    throw { kind: "workspace_closed", message, outcome_unknown: true } satisfies CommandError;
  }

  async function respond(command: string, payload: unknown): Promise<unknown> {
    if (command === "core_execute" || command === "core_query") {
      const { workspace, ...asked } = payload as { workspace?: string | null };
      calls.push({ command, payload: asked, workspace: workspace ?? null });
    } else {
      calls.push({ command, payload });
    }
    const tagged =
      command === "core_execute"
        ? read(payload, "command")
        : command === "core_query"
          ? read(payload, "query")
          : null;
    const key = tagged ? `${command}:${tagged.type}` : command;
    await state.queued.get(key);
    // As in the shell, the workspace a call names is judged when the shell runs the call, against
    // the workspace that is open then: a call for one that is no longer open is refused and runs
    // nothing. A core call that names none (the app has not been told which one is open) runs on
    // the open one; an export or a backup has to name one.
    const namesWorkspace = NAMES_WORKSPACE.has(command);
    if (tagged || namesWorkspace) {
      const { workspace } = payload as { workspace?: string | null };
      if (namesWorkspace && typeof workspace !== "string") {
        throw `invalid args \`workspace\` for command \`${command}\`: missing`;
      }
      if (workspace != null && workspace !== state.openWorkspaceId) {
        throw {
          kind: "workspace_changed",
          message: `the workspace ${workspace} is no longer the open one`,
        } satisfies CommandError;
      }
    }
    // The workspace the call was judged against: what it does is done to this one, whichever is
    // open when a gate lets it go on.
    const judgedId = state.openWorkspaceId;
    const judged = state.workspaces.find((workspace) => workspace.id === judgedId) as WorkspaceSummary_Serialize;
    await state.gates.get(key);
    const failure = state.failNext.get(key);
    if (failure) {
      state.failNext.delete(key);
      failure();
    }
    if (state.closed && tagged) {
      throw {
        kind: "workspace_closed",
        message: "the workspace was closed after a failed write and could not be opened again",
        outcome_unknown: false,
      } satisfies CommandError;
    }
    if ((command === "core_execute" || command === "attachment_add") && isReadOnly(judged)) {
      throw {
        kind: "read_only",
        doc_version: 9,
        supported: 2,
        message:
          "the document has schema version 9; this Keel supports up to 2 and opens it read-only",
      } satisfies CommandError;
    }
    switch (key) {
      case "attachment_add":
        return await attachFile(payload as { node: string; path: string });
      case "attachment_open": {
        const asked = payload as { node: string; sha256: string };
        openedType(asked);
        attachedContent(asked);
        return null;
      }
      case "attachment_save": {
        const asked = payload as { node: string; sha256: string; path: string };
        const spelled = (file: string) => file.toLowerCase().replaceAll("/", "\\");
        if (spelled(asked.path).startsWith(`${spelled(judged.dir)}\\`)) {
          throw refusal(`invalid: an attachment cannot be saved into the workspace folder: ${asked.path}`);
        }
        attachedContent(asked);
        return null;
      }
      case "attachment_missing": {
        const { sha256s } = payload as { sha256s: string[] };
        return sha256s.filter((sha256) => state.missingContent.has(sha256));
      }
      case "core_execute:add_attachment": {
        // As the core runs it for an undo: the content has to be in the store.
        const { node: id, sha256, file_name, media_type } = tagged as unknown as {
          node: string;
          sha256: string;
          file_name: string;
          media_type: string;
        };
        const target = liveNode(id);
        if (state.missingContent.has(sha256)) {
          throw refusal(`invalid: the attachment store holds no content ${sha256}`);
        }
        const size = [...state.files.values()].find((file) => contentHash(file.content) === sha256)?.size ?? 1200;
        return await addReference(target, { sha256, file_name, media_type, size });
      }
      case "core_execute:remove_attachment": {
        const { node: id, sha256 } = tagged as unknown as { node: string; sha256: string };
        const target = liveNode(id);
        const held = target.attachments.find((one) => one.sha256 === sha256);
        if (!held) {
          version += 1;
          return executed(version, []);
        }
        target.attachments = target.attachments.filter((one) => one !== held);
        const inverse: Command_Serialize | null = state.missingContent.has(sha256)
          ? null
          : { type: "add_attachment", node: id, sha256, file_name: held.file_name, media_type: held.media_type };
        return await sendChange([changedNode(id)], inverse);
      }
      case "app_info":
        return { name: "Keel", version: "0.0.0" };
      case "workspace_info": {
        const { retry } = payload as { retry: boolean };
        if (state.startupError) {
          if (retry && state.startupFixed) state.startupError = null;
          else throw state.startupError;
        }
        if (state.closed) {
          if (!retry) throw { kind: "storage", message: "the workspace is closed" } satisfies CommandError;
          if (state.reopenError) throw state.reopenError;
          state.closed = false;
          state.importPlan = null;
        }
        return infoOf(state.openWorkspaceId, openWorkspace());
      }
      case "workspaces_list":
        return state.workspaces.map(listed);
      case "workspace_current":
        // As in the shell, no workspace is open while starting has failed.
        if (state.startupError) throw state.startupError;
        return listed(openWorkspace());
      case "data_dir_hazard":
        return state.dataDirHazard;
      case "plugin:dialog|save":
        return state.savePath;
      case "plugin:dialog|open":
        return state.openPath;
      case "backups_folder":
        return state.backupsFolder;
      case "workspace_backup": {
        const { path } = payload as { path: string };
        if (state.startupError) throw state.startupError;
        return {
          path,
          size: "1234567",
          restores_read_only: false,
          unread_changes: 0,
          mismatched_attachments: 0,
          ...state.backupReport,
        } satisfies WorkspaceBackup;
      }
      case "export_json":
      case "export_csv": {
        const { path, project } = payload as { path: string; project: string | null };
        // As the shell, whose CSV command takes no export without a project.
        if (command === "export_csv" && project === null) {
          throw "invalid args `project` for command `export_csv`: invalid type: null";
        }
        if (state.startupError) throw state.startupError;
        // As the shell, which compares canonical paths: case and the separator do not tell two apart.
        const spelled = (file: string) => file.toLowerCase().replaceAll("/", "\\");
        if (spelled(path).startsWith(`${spelled(judged.dir)}\\`)) {
          throw refusal(`invalid: an export cannot be written into the workspace folder: ${path}`);
        }
        // As the core, which refuses a project the workspace does not have or has deleted.
        if (project !== null) {
          const found = state.projects.find((candidate) => candidate.id === project);
          if (!found) throw notFound("project", project);
          if (found.tombstone) throw refusal(`invalid: project ${project} is deleted`);
        }
        return null;
      }
      case "plugin:opener|reveal_item_in_dir":
        return null;
      case "workspace_restore":
        return restoreBackup(payload as { path: string; setAsideExisting: boolean });
      case "import_csv_plan":
        return importPlan(payload);
      case "import_csv_apply":
        return importApply(payload, isReadOnly(judged));
      case "import_csv_discard":
        csvSession();
        state.importPlan = null;
        return null;
      case "workspace_create": {
        const { name } = payload as { name: string };
        const id = `w${state.workspaces.length + 1}`;
        const created = { id, dir: `C:\\data\\workspaces\\${id}`, name, read_only: false, problem: null };
        state.workspaces.push(created);
        return created;
      }
      case "workspace_open": {
        const { id } = payload as { id: string };
        const target = state.workspaces.find((workspace) => workspace.id === id);
        if (!target) throw { kind: "not_found", entity: "workspace", id, message: `workspace ${id} not found` } satisfies CommandError;
        // As in the shell, a plan goes with the session it was made in.
        if (id !== state.openWorkspaceId) state.importPlan = null;
        state.openWorkspaceId = id;
        // As in the shell, opening a workspace after a failed start makes it the open one.
        state.startupError = null;
        return infoOf(id, target);
      }
      case "core_execute:rename_workspace": {
        const { name } = tagged as unknown as { name: string };
        const was = judged.name;
        judged.name = name;
        return await sendChange(
          [{ type: "workspace", id: judgedId }],
          // The core's inverse of a rename gives the name it replaced back; the first naming has none.
          was ? { type: "rename_workspace", name: was } : null,
        );
      }
      case "core_query:list_projects": {
        if (state.wrongAnswer) {
          const answer = state.wrongAnswer;
          state.wrongAnswer = null;
          return answer;
        }
        const { include_deleted } = tagged as unknown as { include_deleted?: boolean };
        return {
          type: "projects",
          value: state.projects.filter((project) => include_deleted || !project.tombstone),
        } satisfies QueryResult_Serialize;
      }
      case "core_query:get_project": {
        const { id } = tagged as unknown as { id: string };
        return {
          type: "project",
          value: state.projects.find((project) => project.id === id) ?? null,
        } satisfies QueryResult_Serialize;
      }
      case "core_query:get_item": {
        const { id, include_deleted } = tagged as unknown as { id: string; include_deleted?: boolean };
        const found = state.items.find((candidate) => candidate.id === id);
        const project = projectOf(id);
        return {
          type: "item",
          value:
            found && (include_deleted || !found.tombstone)
              ? {
                  node: found,
                  parent: parentOf(id),
                  shown_status: found.status,
                  project,
                  description: "",
                  unreadable_fields: unreadableFields(found, state.fields),
                  version: version.toString(16).padStart(2, "0"),
                }
              : null,
        } satisfies QueryResult_Serialize;
      }
      // As in the core: the text is upper-cased in ASCII and read as an item key (else no item); an
      // item whose current key it is comes before one that has it as an alias, then the earlier
      // creation, then the ID; the first of those that `get_item` answers is the answer. The mock
      // knows no index, so it ranks from `state.items` alone.
      case "core_query:item_by_key": {
        const { key: text, include_deleted } = tagged as unknown as { key: string; include_deleted?: boolean };
        const wanted = text.replace(/[a-z]/g, (letter) => letter.toUpperCase());
        const parsed = /^[A-Z]{2,10}-([1-9][0-9]*)$/.exec(wanted);
        if (!parsed || Number(parsed[1]) > MAX_ITEM_NUMBER) {
          return { type: "item", value: null } satisfies QueryResult_Serialize;
        }
        // An item is shown nowhere when every node above some deleted one is deleted too: below a
        // deleted project, which marks nothing. A live node below a deleted one stays shown.
        const live = (id: string) => {
          const found = state.items.find((item) => item.id === id) ?? state.projects.find((project) => project.id === id);
          return found !== undefined && !found.tombstone;
        };
        const above = (id: string): string | undefined => (state.projects.some((project) => project.id === id) ? undefined : parentOf(id));
        const shownSomewhere = (id: string) => {
          let at = id;
          for (let steps = 0; steps < MAX_PLACEMENT_STEPS; steps++) {
            const parent = above(at);
            if (parent === undefined) return true;
            let ancestor: string = parent;
            for (let hops = 0; !live(ancestor); hops++) {
              const up: string | undefined = hops < MAX_PLACEMENT_STEPS ? above(ancestor) : undefined;
              if (up === undefined) return false;
              ancestor = up;
            }
            at = ancestor;
          }
          return false;
        };
        const found = state.items
          .filter((item) => item.key === wanted || item.key_aliases.includes(wanted))
          .filter((item) => include_deleted || (!item.tombstone && shownSomewhere(item.id)))
          .sort((a, b) => Number(a.key !== wanted) - Number(b.key !== wanted) || byCreation(a, b))[0];
        if (!found) return { type: "item", value: null } satisfies QueryResult_Serialize;
        return respond("core_query", { query: { type: "get_item", id: found.id, include_deleted: include_deleted === true } });
      }
      case "core_query:list_fields": {
        const { include_deleted } = tagged as unknown as { include_deleted?: boolean };
        return {
          type: "fields",
          value: state.fields.filter((candidate) => include_deleted || !candidate.tombstone),
        } satisfies QueryResult_Serialize;
      }
      case "core_query:list_people": {
        const { include_deleted } = tagged as unknown as { include_deleted?: boolean };
        return {
          type: "people",
          value: state.people.filter((candidate) => include_deleted || !candidate.tombstone),
        } satisfies QueryResult_Serialize;
      }
      case "core_query:list_workflows":
        return { type: "workflows", value: state.workflows } satisfies QueryResult_Serialize;
      case "core_query:items": {
        const { page, filter, sort, include_deleted } = tagged as unknown as {
          page?: { limit?: number; offset?: number };
          filter?: Filter_Serialize;
          sort?: { key: SortKey; direction?: "ascending" | "descending" }[];
          include_deleted?: boolean;
        };
        const offset = page?.offset ?? 0;
        // Only the `status`, `project` and `deleted` predicates are read, the first on the shown status, as the core does.
        const statuses = statusesOf(filter);
        const excluded = excludedStatusesOf(filter);
        const deleted = deletedOf(filter);
        const projects = projectsOf(filter);
        const shownStatus = (item: Node_Serialize) =>
          (state.shownStatus.has(item.id) ? state.shownStatus.get(item.id) : item.status) ?? "";
        const matching = state.items.filter(
          (item) =>
            (include_deleted || !item.tombstone) &&
            (deleted === null || (item.tombstone !== null) === deleted) &&
            (projects === null || projects.includes(projectOf(item.id))) &&
            (statuses === null || statuses.includes(shownStatus(item))) &&
            !excluded.includes(shownStatus(item)),
        );
        // Only an order by the last change, the time of deletion, rank or the tree is read; any other
        // keeps the order of the fixtures. Ranks are numbers here, and items of one rank stay in the order of
        // the fixtures (the core orders them by ID).
        const sign = sort?.[0]?.direction === "descending" ? -1 : 1;
        if (sort?.[0]?.key.type === "updated_at") {
          matching.sort((a, b) => sign * (a.audit.updated_at - b.audit.updated_at));
        } else if (sort?.[0]?.key.type === "deleted_at") {
          // As in the core, an item with no tombstone has no time and comes after the deleted ones either way.
          const time = (item: Node_Serialize) => item.tombstone?.deleted_at ?? null;
          matching.sort((a, b) => {
            const [first, second] = [time(a), time(b)];
            if (first === null || second === null) return Number(first === null) - Number(second === null);
            return sign * (first - second);
          });
        } else if (sort?.[0]?.key.type === "rank") {
          matching.sort((a, b) => sign * (Number(a.rank) - Number(b.rank)));
        } else if (sort?.[0]?.key.type === "tree") {
          const place = new Map(treeOrder(include_deleted === true).map((id, at) => [id, at]));
          matching.sort((a, b) => sign * ((place.get(a.id) ?? 0) - (place.get(b.id) ?? 0)));
        }
        const limit = page?.limit ?? matching.length;
        return {
          type: "items",
          value: {
            rows: matching.slice(offset, offset + limit).map((item) => ({
              node: item,
              shown_status: state.shownStatus.has(item.id)
                ? (state.shownStatus.get(item.id) ?? null)
                : item.status,
              shown_parent: parentOf(item.id),
              project: projectOf(item.id),
            })),
            total: state.itemsTotal ?? matching.length,
          },
        } satisfies QueryResult_Serialize;
      }
      case "core_query:activity": {
        const { since, page } = tagged as unknown as {
          since?: number | null;
          page?: { limit?: number; offset?: number };
        };
        const limit = page?.limit ?? DEFAULT_PAGE_LIMIT;
        if (limit < 1 || limit > MAX_PAGE_LIMIT) {
          throw refusal(`invalid: the page size must be from 1 to ${MAX_PAGE_LIMIT}`);
        }
        const offset = page?.offset ?? 0;
        // As the core orders it: newest `ts` first, then latest Lamport time, then the peer (as text)
        // and the counter, highest first; `since` keeps the entries at or after it.
        const text = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0);
        const matching = state.activity
          .filter((entry) => since === undefined || since === null || entry.ts >= since)
          .sort(
            (a, b) =>
              b.ts - a.ts ||
              b.change.lamport - a.change.lamport ||
              text(b.change.peer, a.change.peer) ||
              b.change.counter - a.change.counter,
          );
        return {
          type: "history",
          value: { entries: matching.slice(offset, offset + limit), total: matching.length },
        } satisfies QueryResult_Serialize;
      }
      case "core_query:search": {
        const { text, page, filter, include_deleted } = tagged as unknown as {
          text: string;
          page?: { limit?: number; offset?: number };
          filter?: Filter_Serialize;
          include_deleted?: boolean;
        };
        if (Array.from(text).length > MAX_SEARCH_TEXT_CHARS) {
          throw refusal(`invalid: the search text is longer than ${MAX_SEARCH_TEXT_CHARS} characters`);
        }
        const terms = searchTerms(text).map((term) => term.toLowerCase());
        if (terms.length > MAX_SEARCH_TERMS) {
          throw refusal(`invalid: the search text has more than ${MAX_SEARCH_TERMS} terms`);
        }
        // Every term has to begin a word of the title or of the description; the order is the order of
        // `items`. As in the core, a deleted item is a candidate only with `include_deleted`, and a
        // `deleted` predicate only picks among the candidates.
        const projects = projectsOf(filter);
        const deleted = deletedOf(filter);
        const matching = state.items.flatMap((item) => {
          const description = state.descriptions.get(item.id) ?? "";
          const inTitle = matchedWords(item.title, terms);
          const inDescription = matchedWords(description, terms);
          const found = (term: string) =>
            matchedWords(item.title, [term]).length > 0 || matchedWords(description, [term]).length > 0;
          const wanted =
            terms.length > 0 &&
            (include_deleted || !item.tombstone) &&
            (deleted === null || (item.tombstone !== null) === deleted) &&
            terms.every(found) &&
            (projects === null || projects.includes(projectOf(item.id)));
          if (!wanted) return [];
          // The core cuts a long description around the first match; the mock keeps all of it.
          const search: SearchMatch_Serialize = {
            title: inTitle,
            excerpt:
              inDescription.length === 0
                ? null
                : { text: description, ranges: inDescription, cut_before: false, cut_after: false },
          };
          return [{ item, search }];
        });
        const offset = page?.offset ?? 0;
        const limit = page?.limit ?? matching.length;
        return {
          type: "items",
          value: {
            rows: matching.slice(offset, offset + limit).map(({ item, search }) => ({
              node: item,
              search,
              shown_status: state.shownStatus.has(item.id)
                ? (state.shownStatus.get(item.id) ?? null)
                : item.status,
              shown_parent: parentOf(item.id),
              project: projectOf(item.id),
            })),
            total: state.searchTotal ?? matching.length,
          },
        } satisfies QueryResult_Serialize;
      }
      case "core_query:markers": {
        // As in the core, the markers of statuses and fields and of projects are in the answer
        // without `nodes`; with `nodes` they are those of the items named (`itemMarkers`).
        const { nodes } = tagged as unknown as { nodes?: string[] | null };
        return {
          type: "markers",
          value: nodes
            ? itemMarkers({ items: state.items, projects: state.projects, fields: state.fields, parentOf, projectOf }, nodes)
            : duplicateMarkers(),
        } satisfies QueryResult_Serialize;
      }
      // The tree is `state.parents`: an item that is not in it is under nothing.
      case "core_query:list_children": {
        const { parent, include_deleted } = tagged as unknown as {
          parent: string;
          include_deleted?: boolean;
        };
        const rows = state.items
          .filter(
            (item) => state.parents.get(item.id) === parent && (include_deleted || !item.tombstone),
          )
          .map((item) => ({
            node: item,
            shown_status: item.status,
            shown_parent: parent,
            project: projectOf(item.id),
          }));
        return { type: "items", value: { rows, total: rows.length } } satisfies QueryResult_Serialize;
      }
      case "core_query:list_dependencies": {
        const { project, include_deleted } = tagged as unknown as { project: string; include_deleted?: boolean };
        return {
          type: "dependencies",
          value: { dependencies: dependencyRows(project, include_deleted === true), unreadable: [] },
        } satisfies QueryResult_Serialize;
      }
      case "core_execute:add_dependency": {
        const { from, to } = tagged as unknown as { from: string; to: string };
        checkAddDependency(from, to);
        const number = state.dependencies.length + 1;
        const dependency: Dependency_Serialize = {
          id: `dep-${String(number).padStart(4, "0")}`,
          from,
          to,
          kind: "finish_to_start",
          created_at: number,
          created_by: PERSON,
          tombstone: null,
        };
        state.dependencies.push(dependency);
        return await sendChange([{ type: "dependency", id: dependency.id }], { type: "remove_dependency", from, to });
      }
      case "core_execute:remove_dependency": {
        // Every live row of the pair gets a tombstone; a pair with no live row changes nothing and writes no commit.
        const { from, to } = tagged as unknown as { from: string; to: string };
        const rows = state.dependencies.filter((row) => !row.tombstone && row.from === from && row.to === to);
        if (rows.length === 0) {
          version += 1;
          return executed(version, []);
        }
        for (const row of rows) row.tombstone = { deleted_at: state.now, deleted_by: PERSON };
        // The inverse adds the pair in the state the removal leaves, and there is none when that is refused.
        const inverse: Command_Serialize | null = mayAddDependency(from, to) ? { type: "add_dependency", from, to } : null;
        return await sendChange(rows.map((row): ChangedEntity => ({ type: "dependency", id: row.id })), inverse);
      }
      case "core_query:list_views": {
        const { scope, include_deleted } = tagged as unknown as {
          scope?: string | null;
          include_deleted?: boolean;
        };
        const views = state.views
          .filter(
            (candidate) =>
              (include_deleted || !candidate.tombstone) &&
              (scope === undefined || scope === null
                ? candidate.scope.type === "workspace"
                : candidate.scope.type === "project" && candidate.scope.project === scope),
          )
          .sort(byRank);
        return { type: "views", value: { views, unreadable: [] } } satisfies QueryResult_Serialize;
      }
      case "core_query:get_view": {
        const { id } = tagged as unknown as { id: string };
        return {
          type: "view",
          value: state.views.find((candidate) => candidate.id === id) ?? null,
        } satisfies QueryResult_Serialize;
      }
      case "core_execute:create_view": {
        // The core's checks that the mock models, in its order (`crates/keel-core/src/commands/view.rs`).
        const created = tagged as unknown as Pick<
          SavedView_Serialize,
          "name" | "kind" | "scope" | "filter" | "sort" | "group_by" | "columns"
        >;
        if (created.name.trim() === "") throw refusal("invalid: the name is empty");
        if (sortsByDeletion(created.sort)) throw refusal(SORT_BY_DELETION);
        if (sortsByTree(created.sort)) throw refusal(SORT_BY_TREE);
        if (created.scope.type === "project") {
          const { project } = created.scope;
          const owner = state.projects.find((candidate) => candidate.id === project);
          if (!owner) throw notFound("project", project);
          if (owner.tombstone) throw refusal(`invalid: project ${project} is deleted`);
        }
        // After every view of the scope, deleted ones included.
        const ranks = state.views
          .filter((candidate) => sameScope(candidate.scope, created.scope))
          .map((candidate) => Number(candidate.rank));
        const id = `v${state.views.length + 1}`;
        state.views.push({
          ...savedView(id, created.name),
          kind: created.kind,
          scope: created.scope,
          filter: created.filter ?? { type: "and", value: [] },
          sort: created.sort ?? [],
          group_by: created.group_by ?? null,
          columns: created.columns ?? [],
          rank: String(Math.max(79, ...ranks) + 1),
        });
        return await sendChange([{ type: "view", id }], { type: "delete_view", id });
      }
      case "core_execute:rename_view": {
        const { id, name } = tagged as unknown as { id: string; name: string };
        const target = editableView(id);
        if (name.trim() === "") throw refusal("invalid: the name is empty");
        if (target.name === name) return executed(version, []);
        const was = target.name;
        target.name = name;
        stampView(target);
        return await sendChange([{ type: "view", id }], { type: "rename_view", id, name: was });
      }
      case "core_execute:update_view": {
        const edit = tagged as unknown as {
          id: string;
          filter?: Patch<Filter_Serialize>;
          sort?: Patch<SavedView_Serialize["sort"]>;
          group_by?: Patch<NonNullable<SavedView_Serialize["group_by"]>>;
          columns?: Patch<SavedView_Serialize["columns"]>;
        };
        const target = editableView(edit.id);
        // A part that is `keep` stays; `clear` is the empty value of the part.
        const apply = <T,>(held: T, patch: Patch<T> | undefined, empty: T): T =>
          patch?.type === "set" ? patch.value : patch?.type === "clear" ? empty : held;
        const next = {
          filter: apply(target.filter, edit.filter, { type: "and", value: [] } as Filter_Serialize),
          sort: apply(target.sort, edit.sort, []),
          group_by: apply<SavedView_Serialize["group_by"]>(
            target.group_by,
            edit.group_by,
            null,
          ),
          columns: apply(target.columns, edit.columns, []),
        };
        const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);
        const changes = (["filter", "sort", "group_by", "columns"] as const).filter(
          (part) => !same(target[part], next[part]),
        );
        if (changes.length === 0) return executed(version, []);
        // The core checks the view the update leaves, whichever part it changes.
        if (sortsByDeletion(next.sort)) throw refusal(SORT_BY_DELETION);
        if (sortsByTree(next.sort)) throw refusal(SORT_BY_TREE);
        // The inverse sets each part that changed back, and leaves the others alone.
        const inverse: Command_Serialize = {
          type: "update_view",
          id: edit.id,
          filter: changes.includes("filter") ? { type: "set", value: target.filter } : { type: "keep" },
          sort: changes.includes("sort") ? { type: "set", value: target.sort } : { type: "keep" },
          group_by: !changes.includes("group_by")
            ? { type: "keep" }
            : target.group_by
              ? { type: "set", value: target.group_by }
              : { type: "clear" },
          columns: changes.includes("columns")
            ? { type: "set", value: target.columns }
            : { type: "keep" },
        };
        Object.assign(target, next);
        stampView(target);
        return await sendChange([{ type: "view", id: edit.id }], inverse);
      }
      case "core_execute:reorder_view": {
        const { id, between } = tagged as unknown as { id: string; between: (string | null)[] };
        const target = editableView(id);
        const [lowerId, upperId] = between;
        const rankOf = (other: string | null) => {
          if (other === null) return null;
          const found = editableView(other);
          if (other === id || !sameScope(found.scope, target.scope)) {
            throw refusal(`invalid: ${other} is not another view of the same scope`);
          }
          return Number(found.rank);
        };
        const [lower, upper] = [rankOf(lowerId), rankOf(upperId)];
        const held = Number(target.rank);
        // As in the core, a view that is between its neighbours by rank already is not written.
        if ((lower === null || lower < held) && (upper === null || held < upper)) {
          return executed(version, []);
        }
        const live = state.views
          .filter((other) => other !== target && !other.tombstone && sameScope(other.scope, target.scope))
          .sort(byRank);
        const below = [...live].reverse().find((other) => Number(other.rank) < held);
        const above = live.find((other) => Number(other.rank) > held);
        if (lower !== null && upper !== null) target.rank = String((lower + upper) / 2);
        else if (lower !== null) target.rank = String(lower + 1);
        else if (upper !== null) target.rank = String(upper - 1);
        stampView(target);
        return await sendChange([{ type: "view", id }], {
          type: "reorder_view",
          id,
          between: [below?.id ?? null, above?.id ?? null],
        });
      }
      case "core_execute:delete_view":
      case "core_execute:restore_view": {
        const { type, id } = tagged as unknown as { type: string; id: string };
        const target = state.views.find((candidate) => candidate.id === id);
        if (!target) throw notFound("view", id);
        if (type === "delete_view") {
          if (target.tombstone) throw refusal(`invalid: view ${id} is already deleted`);
          target.tombstone = { deleted_at: 0, deleted_by: PERSON };
        } else {
          if (!target.tombstone) throw refusal(`invalid: view ${id} is not deleted`);
          target.tombstone = null;
        }
        return await sendChange([{ type: "view", id }], {
          type: type === "delete_view" ? "restore_view" : "delete_view",
          id,
        });
      }
      case "core_execute:create_project": {
        const { name, key_prefix } = tagged as unknown as { name: string; key_prefix: string };
        const id = `p${state.projects.length + 1}`;
        state.projects.push(node(id, "project", key_prefix, name));
        return await sendChange([{ type: "project", id }]);
      }
      case "core_execute:rename_project":
      case "core_execute:delete_project":
      case "core_execute:restore_project": {
        const edit = tagged as unknown as { type: string; id: string; name?: string };
        const target = state.projects.find((candidate) => candidate.id === edit.id);
        const was = target?.title;
        if (target) {
          if (edit.type === "rename_project" && edit.name !== undefined) target.title = edit.name;
          if (edit.type === "delete_project") target.tombstone = { deleted_at: 0, deleted_by: PERSON };
          if (edit.type === "restore_project") target.tombstone = null;
        }
        // The inverses of the core: a delete and a restore undo each other, a rename goes back to the old name.
        const inverse: Command_Serialize | null =
          edit.type === "delete_project"
            ? { type: "restore_project", id: edit.id }
            : edit.type === "restore_project"
              ? { type: "delete_project", id: edit.id }
              : was === undefined
                ? null
                : { type: "rename_project", id: edit.id, name: was };
        return await sendChange([{ type: "project", id: edit.id }], inverse);
      }
      case "core_execute:set_project_key_prefix": {
        // The core's checks, in its order and with its texts (`crates/keel-core/src/commands/project.rs`).
        const { project: id, key_prefix } = tagged as unknown as { project: string; key_prefix: string };
        const target = state.projects.find((candidate) => candidate.id === id);
        if (!target) throw notFound("project", id);
        if (target.tombstone) throw refusal(`invalid: project ${id} is deleted`);
        const wanted = key_prefix.replace(/[a-z]/g, (letter) => letter.toUpperCase());
        if (!/^[A-Z]{2,10}$/.test(wanted)) {
          throw refusal(`invalid: not a project key (2 to 10 uppercase ASCII letters): ${JSON.stringify(wanted)}`);
        }
        // The prefix the project has changes nothing. A prefix of another project, live or deleted, is taken.
        if (target.key === wanted) return executed(version, []);
        if (state.projects.some((candidate) => candidate.id !== id && candidate.key === wanted)) {
          throw refusal(`invalid: the key prefix ${wanted} is already used by a project`);
        }
        // The core also rewrites the key of every item of the project; the mock does not model that.
        target.key = wanted;
        // No inverse: the command rewrites the key of every item and adds aliases that nothing removes.
        return await sendChange([{ type: "project", id }]);
      }
      case "core_execute:create_item": {
        const created = tagged as unknown as {
          kind: NodeKind;
          parent: string;
          title: string;
          status?: string | null;
          priority?: Node_Serialize["priority"];
          assignees?: string[];
          start_date?: string | null;
          due_date?: string | null;
          fields?: Node_Serialize["field_values"];
        };
        const id = `i${state.items.length + 1}`;
        const item = node(
          id,
          created.kind,
          `${created.parent}-${state.items.length + 1}`,
          created.title,
        );
        item.status = created.status ?? null;
        item.priority = created.priority ?? null;
        item.assignees = created.assignees ?? [];
        item.start_date = created.start_date ?? null;
        item.due_date = created.due_date ?? null;
        item.field_values = created.fields ?? {};
        // A new item is last, as the core ranks it after the last one.
        item.rank = String(Math.max(0, ...state.items.map((entry) => Number(entry.rank))) + 1);
        state.items.push(item);
        state.parents.set(id, created.parent);
        state.itemProjects.set(id, projectOfNode(created.parent));
        return await sendChange([{ type: "item", id }]);
      }
      case "core_execute:update_item": {
        const { id, title, ...patches } = tagged as unknown as {
          id: string;
          title?: string;
          start_date?: Patch<string>;
          due_date?: Patch<string>;
          priority?: Patch<string>;
        };
        const item = state.items.find((candidate) => candidate.id === id);
        // As the core does: an item that is not there is not found, a deleted one refuses every
        // edit, and a due date before the start date is refused with the core's text.
        if (!item) throw notFound("item", id);
        if (item.tombstone) throw refusal(`invalid: item ${id} is deleted`);
        const after = {
          start_date: patchedValue(patches.start_date, item.start_date),
          due_date: patchedValue(patches.due_date, item.due_date),
        };
        if (after.start_date !== null && after.due_date !== null && after.due_date < after.start_date) {
          throw refusal(
            `invalid: the due date ${after.due_date} is before the start date ${after.start_date}`,
          );
        }
        // As the core does, the inverse is an `update_item` that puts back what the edit changed:
        // the old title, and each date that changed (a date that stays is kept).
        const oldTitle = title && title !== item.title ? item.title : null;
        const inverse: Command_Serialize | null =
          oldTitle === null &&
          after.start_date === item.start_date &&
          after.due_date === item.due_date
            ? null
            : {
                type: "update_item",
                id,
                title: oldTitle,
                start_date: undoPatch(item.start_date, after.start_date),
                due_date: undoPatch(item.due_date, after.due_date),
                priority: { type: "keep" },
              };
        let edited = oldTitle !== null;
        if (title) item.title = title;
        for (const field of ["start_date", "due_date", "priority"] as const) {
          const patch = patches[field];
          const value = patch?.type === "set" ? patch.value : patch?.type === "clear" ? null : undefined;
          if (value !== undefined && item[field] !== value) {
            Object.assign(item, { [field]: value });
            edited = true;
          }
        }
        // The core stamps an edit that changes what the item holds, and a view that waits for the
        // stamp to move shows the stored values.
        if (edited) stamp(item);
        return await sendChange([{ type: "item", id }], inverse);
      }
      case "core_execute:delete_item":
      case "core_execute:restore_item": {
        const { type, id } = tagged as unknown as { type: string; id: string };
        const { changed, inverse } = deleteOrRestore(type, id);
        return await sendChange(changed, inverse);
      }
      case "core_execute:move_item": {
        // The core's checks that the mock models, in its order and with its texts
        // (`crates/keel-core/src/commands/item.rs`); which kind may go under which is not one.
        const { id, new_parent, place } = tagged as unknown as {
          id: string;
          new_parent: string;
          place: Place;
        };
        const item = state.items.find((candidate) => candidate.id === id && !candidate.tombstone);
        if (!item) throw notFound("item", id);
        const isNode = (candidate: string) =>
          state.projects.some((project) => project.id === candidate) ||
          state.items.some((entry) => entry.id === candidate);
        if (!isNode(new_parent)) throw notFound("parent", new_parent);
        for (let above: string | undefined = new_parent; above !== undefined; above = state.parents.get(above)) {
          if (above === id) {
            throw refusal(`invalid: moving ${id} under ${new_parent} would put it inside its own subtree`);
          }
        }
        if (projectOf(id) !== projectOfNode(new_parent)) {
          throw refusal(`invalid: ${id} is not in the same project as ${new_parent}`);
        }
        if (place.type === "after" && (place.value === id || parentOf(place.value) !== new_parent)) {
          throw refusal(`invalid: ${place.value} is not a child of ${new_parent}`);
        }
        const siblingsOf = (parent: string) => state.items.filter((entry) => parentOf(entry.id) === parent);
        // The inverse moves the item back under its parent, after the sibling before it or first.
        const oldParent = parentOf(id);
        const before = siblingsOf(oldParent);
        const at = before.indexOf(item);
        const others = siblingsOf(new_parent).filter((entry) => entry !== item);
        const index =
          place.type === "first"
            ? 0
            : place.type === "last"
              ? others.length
              : others.findIndex((entry) => entry.id === place.value) + 1;
        const inverse: Command_Serialize | null =
          oldParent === new_parent && index === at
            ? null
            : {
                type: "move_item",
                id,
                new_parent: oldParent,
                place: at > 0 ? { type: "after", value: before[at - 1].id } : { type: "first" },
              };
        // The order of the fixtures is the order of the siblings: the item takes its place among them.
        state.items.splice(state.items.indexOf(item), 1);
        const previous = others[index - 1];
        const following = others[index];
        if (previous) state.items.splice(state.items.indexOf(previous) + 1, 0, item);
        else if (following) state.items.splice(state.items.indexOf(following), 0, item);
        else state.items.push(item);
        state.parents.set(id, new_parent);
        state.itemProjects.set(id, projectOfNode(new_parent));
        return await sendChange([{ type: "item", id }], inverse);
      }
      case "core_execute:set_status":
      case "core_execute:reorder_item":
        return await sendChange(applyItemCommand(tagged as Tagged));
      case "core_execute:batch": {
        // All or nothing: the items are as they were when a command of the batch is refused.
        const { commands } = tagged as unknown as { commands: Tagged[] };
        const before = {
          items: [...state.items],
          statuses: state.items.map((item) => [item, item.status] as const),
          audits: state.items.map((item) => [item, item.audit] as const),
          ranks: state.items.map((item) => [item, item.rank] as const),
          tombstones: state.items.map((item) => [item, item.tombstone] as const),
          shown: new Map(state.shownStatus),
        };
        const changed: ChangedEntity[] = [];
        try {
          for (const inner of commands) changed.push(...applyItemCommand(inner));
        } catch (failure) {
          state.items.splice(0, state.items.length, ...before.items);
          for (const [item, status] of before.statuses) item.status = status;
          for (const [item, audit] of before.audits) item.audit = audit;
          for (const [item, rank] of before.ranks) item.rank = rank;
          for (const [item, tombstone] of before.tombstones) item.tombstone = tombstone;
          state.shownStatus.clear();
          for (const [id, status] of before.shown) state.shownStatus.set(id, status);
          throw failure;
        }
        return await sendChange(changed);
      }
      case "core_execute:set_assignees": {
        const { id, persons } = tagged as unknown as { id: string; persons: string[] };
        const item = state.items.find((candidate) => candidate.id === id);
        if (item) {
          const changes =
            item.assignees.length !== persons.length ||
            persons.some((person) => !item.assignees.includes(person));
          item.assignees = persons;
          if (changes) stamp(item);
        }
        return await sendChange([{ type: "item", id }]);
      }
      case "core_execute:create_workflow": {
        const { name, statuses } = tagged as unknown as {
          name: string;
          statuses: { name: string; category: StatusCategory; color: string }[];
        };
        const id = `w${state.workflows.length + 1}`;
        const created = workflow(
          id,
          statuses.map((status, index) => ({ ...status, id: `${id}-s${index + 1}` })),
        );
        created.name = name;
        state.workflows.push(created);
        return await sendChange([
          { type: "workflow", id },
          ...created.statuses.map((status): ChangedEntity => ({ type: "status", id: status.id })),
        ]);
      }
      case "core_execute:rename_workflow": {
        const { id, name } = tagged as unknown as { id: string; name: string };
        const found = state.workflows.find((candidate) => candidate.id === id);
        if (found) found.name = name;
        return await sendChange([{ type: "workflow", id }]);
      }
      case "core_execute:add_status": {
        const added = tagged as unknown as {
          workflow: string;
          name: string;
          category: StatusCategory;
          color: string;
          after?: string | null;
        };
        const found = state.workflows.find((candidate) => candidate.id === added.workflow);
        const id = `${added.workflow}-s${(found?.statuses.length ?? 0) + 1}`;
        const ranks = (found?.statuses ?? []).map((status) => Number(status.rank));
        found?.statuses.push({
          id,
          name: added.name,
          category: added.category,
          color: added.color,
          rank: String(Math.max(0, ...ranks) + 1),
          tombstone: null,
        });
        return await sendChange([
          { type: "workflow", id: added.workflow },
          { type: "status", id },
        ]);
      }
      case "core_execute:rename_status":
      case "core_execute:set_status_category":
      case "core_execute:reorder_status":
      case "core_execute:delete_status": {
        const edit = tagged as unknown as {
          type: string;
          status: string;
          name?: string;
          category?: StatusCategory;
          between?: (string | null)[];
          move_items_to?: string;
        };
        const owner = state.workflows.find((candidate) =>
          candidate.statuses.some((status) => status.id === edit.status),
        );
        const target = owner?.statuses.find((status) => status.id === edit.status);
        if (owner && target) {
          if (edit.type === "rename_status" && edit.name) target.name = edit.name;
          if (edit.type === "set_status_category" && edit.category) target.category = edit.category;
          if (edit.type === "reorder_status" && edit.between) {
            // The rank halfway between the neighbours' (an end of the list is one step past the last).
            const rankOf = (id: string | null | undefined, fallback: number) =>
              owner.statuses.find((status) => status.id === id)?.rank ?? String(fallback);
            const ranks = owner.statuses.map((status) => Number(status.rank));
            const low = Number(rankOf(edit.between[0], Math.min(...ranks) - 1));
            const high = Number(rankOf(edit.between[1], Math.max(...ranks) + 1));
            target.rank = String((low + high) / 2);
          }
          if (edit.type === "delete_status") {
            target.tombstone = { deleted_at: 0, deleted_by: PERSON };
            for (const item of state.items) {
              if (item.status === edit.status) {
                item.status = edit.move_items_to ?? null;
                stamp(item);
              }
            }
          }
        }
        return await sendChange([
          { type: "workflow", id: owner?.id ?? "" },
          { type: "status", id: edit.status },
        ]);
      }
      case "core_execute:set_transitions": {
        const { workflow: id, transitions } = tagged as unknown as {
          workflow: string;
          transitions?: [string, string][] | null;
        };
        const found = state.workflows.find((candidate) => candidate.id === id);
        if (!found) throw notFound("workflow", id);
        const live = new Set(found.statuses.filter((status) => !status.tombstone).map((status) => status.id));
        for (const end of (transitions ?? []).flat()) {
          if (!live.has(end)) throw refusal(`invalid: status ${end} is not in the workflow`);
        }
        found.transitions = transitions ?? null;
        return await sendChange([{ type: "workflow", id }]);
      }
      case "core_execute:set_project_workflow": {
        // Every item of the fixtures belongs to the project, and the core checks as below.
        const { project: projectId, workflow: id, mapping } = tagged as unknown as {
          project: string;
          workflow: string;
          mapping: Record<string, string>;
        };
        const project = state.projects.find((candidate) => candidate.id === projectId);
        if (!project) throw notFound("project", projectId);
        const target = state.workflows.find((candidate) => candidate.id === id && !candidate.tombstone);
        if (!target) throw refusal(`invalid: unknown workflow ${id}`);
        if (project.workflow === id) throw refusal("invalid: the project already follows this workflow");
        const shown = (item: Node_Serialize) =>
          (state.shownStatus.has(item.id) ? state.shownStatus.get(item.id) : item.status) ?? "";
        const unmapped = state.items.map(shown).find((status) => !has(mapping, status));
        if (unmapped !== undefined) throw refusal(`invalid: status ${unmapped} is in use and has no mapping`);
        const available = new Set(target.statuses.filter((status) => !status.tombstone).map((status) => status.id));
        for (const [from, to] of Object.entries(mapping)) {
          if (!available.has(to)) {
            throw refusal(`invalid: status ${from} maps to ${to}, which is not a live status of the new workflow`);
          }
        }
        for (const item of state.items) {
          const moved = mapping[shown(item)] ?? item.status;
          if (moved !== item.status) stamp(item);
          item.status = moved;
          state.shownStatus.delete(item.id);
        }
        project.workflow = id;
        return await sendChange([
          { type: "project", id: projectId },
          ...state.items.map((item): ChangedEntity => ({ type: "item", id: item.id })),
        ]);
      }
      case "core_execute:create_field": {
        const created = tagged as unknown as {
          name: string;
          field_type: FieldType;
          options?: string[];
        };
        const id = `f${state.fields.length + 1}`;
        const added = field(id, created.name, created.field_type, created.options ?? []);
        state.fields.push(added);
        return await sendChange([
          { type: "field", id },
          ...added.options.map((option): ChangedEntity => ({ type: "field_option", id: option.id })),
        ]);
      }
      case "core_execute:rename_field":
      case "core_execute:set_field_required":
      case "core_execute:delete_field":
      case "core_execute:restore_field": {
        const edit = tagged as unknown as {
          type: string;
          field: string;
          name?: string;
          required?: boolean;
        };
        const target = state.fields.find((candidate) => candidate.id === edit.field);
        if (target) {
          if (edit.type === "rename_field" && edit.name) target.name = edit.name;
          if (edit.type === "set_field_required") target.required = edit.required ?? false;
          if (edit.type === "delete_field") target.tombstone = { deleted_at: 0, deleted_by: PERSON };
          if (edit.type === "restore_field") target.tombstone = null;
        }
        return await sendChange([{ type: "field", id: edit.field }]);
      }
      case "core_execute:change_field_type": {
        const edit = tagged as unknown as { field: string; new_type: FieldType };
        const target = state.fields.find((candidate) => candidate.id === edit.field);
        if (!target) {
          throw {
            kind: "not_found",
            entity: "field",
            id: edit.field,
            message: `field ${edit.field} not found`,
          } satisfies CommandError;
        }
        target.field_type = edit.new_type;
        const dropped = state.droppedValues;
        return await sendChange([
          { type: "field", id: edit.field },
          ...dropped.map((value): ChangedEntity => ({ type: "item", id: value.item })),
          ...dropped.map((value): ChangedEntity => ({ type: "dropped_value", id: value })),
        ]);
      }
      case "core_execute:create_person": {
        const created = tagged as unknown as {
          kind: Person_Serialize["kind"];
          display_name: string;
          email?: string | null;
        };
        const bad = emailRefusal(created.email);
        if (bad) throw bad;
        const id = `u${state.people.length + 1}`;
        const added = person(id, created.display_name);
        added.kind = created.kind;
        added.email = created.email ?? null;
        state.people.push(added);
        return await sendChange([{ type: "person", id }]);
      }
      case "core_execute:update_person":
      case "core_execute:delete_person":
      case "core_execute:restore_person": {
        const edit = tagged as unknown as {
          type: string;
          id: string;
          display_name?: string;
          email?: string | null;
        };
        const target = state.people.find((candidate) => candidate.id === edit.id);
        if (target) {
          if (edit.type === "update_person") {
            const bad = (edit.email ?? null) === target.email ? null : emailRefusal(edit.email);
            if (bad) throw bad;
            target.display_name = edit.display_name ?? target.display_name;
            target.email = edit.email ?? null;
          }
          if (edit.type === "delete_person") target.tombstone = { deleted_at: 0, deleted_by: PERSON };
          if (edit.type === "restore_person") target.tombstone = null;
        }
        return await sendChange([{ type: "person", id: edit.id }]);
      }
      case "core_execute:add_field_option":
      case "core_execute:rename_field_option":
      case "core_execute:reorder_field_option":
      case "core_execute:delete_field_option": {
        const edit = tagged as unknown as {
          type: string;
          field: string;
          option?: string;
          name?: string;
          between?: (string | null)[];
        };
        const owner = state.fields.find((candidate) => candidate.id === edit.field);
        let optionId = edit.option ?? "";
        if (owner && edit.type === "add_field_option") {
          optionId = `${owner.id}-o${owner.options.length + 1}`;
          const ranks = owner.options.map((option) => Number(option.rank));
          owner.options.push({
            id: optionId,
            name: edit.name?.trim() ?? "",
            rank: String(Math.max(0, ...ranks) + 1),
            tombstone: null,
          });
        }
        const target = owner?.options.find((option) => option.id === edit.option);
        if (owner && target) {
          if (edit.type === "rename_field_option" && edit.name) target.name = edit.name;
          if (edit.type === "delete_field_option") {
            target.tombstone = { deleted_at: 0, deleted_by: PERSON };
          }
          if (edit.type === "reorder_field_option" && edit.between) {
            // The rank halfway between the neighbours' (an end of the list is one step past the last).
            const rankOf = (id: string | null | undefined, fallback: number) =>
              owner.options.find((option) => option.id === id)?.rank ?? String(fallback);
            const ranks = owner.options.map((option) => Number(option.rank));
            const low = Number(rankOf(edit.between[0], Math.min(...ranks) - 1));
            const high = Number(rankOf(edit.between[1], Math.max(...ranks) + 1));
            target.rank = String((low + high) / 2);
          }
        }
        return await sendChange([
          { type: "field", id: edit.field },
          { type: "field_option", id: optionId },
        ]);
      }
      case "core_execute:enable_field_for_project":
      case "core_execute:disable_field_for_project": {
        const edit = tagged as unknown as { type: string; field: string; project: string };
        const owner = state.projects.find((candidate) => candidate.id === edit.project);
        if (owner) {
          const others = owner.enabled_fields.filter((id) => id !== edit.field);
          owner.enabled_fields =
            edit.type === "enable_field_for_project" ? [...others, edit.field] : others;
        }
        return await sendChange([{ type: "project", id: edit.project }]);
      }
      default:
        throw new Error(`unexpected command ${key}`);
    }
  }

  /** The nodes below an item in the tree, at any depth, deleted or not. */
  const below = (root: string): Node_Serialize[] =>
    state.items
      .filter((item) => state.parents.get(item.id) === root)
      .flatMap((item) => [item, ...below(item.id)]);

  /** `delete_item` and `restore_item`: what they changed, and the command the core answers to undo them. */
  function deleteOrRestore(type: string, id: string): { changed: ChangedEntity[]; inverse: Command_Serialize | null } {
    const target = state.items.find((candidate) => candidate.id === id);
    if (!target) throw notFound("item", id);
    if (type === "delete_item") {
      // What the core's deletion marks: every live node below the item, with the item as the root.
      if (target.tombstone) throw refusal(`invalid: item ${id} is already deleted`);
      const marked = below(id).filter((item) => !item.tombstone);
      target.tombstone = { deleted_at: state.now, deleted_by: PERSON };
      for (const item of marked) {
        item.tombstone = { deleted_at: state.now, deleted_by: PERSON, cascaded_from: id };
      }
      // The core's inverse of a deletion is the restore of the item.
      return {
        changed: [{ type: "item", id }, ...marked.map((item): ChangedEntity => ({ type: "item", id: item.id }))],
        inverse: { type: "restore_item", id },
      };
    }
    if (!target.tombstone) throw refusal(`invalid: item ${id} is not deleted`);
    // A restore brings back the item and exactly the nodes its deletion marked.
    const subtree = below(id);
    const liveBelow = subtree.filter((item) => !item.tombstone);
    const unmarked = state.items.filter((item) => item.tombstone?.cascaded_from === id);
    target.tombstone = null;
    for (const item of unmarked) item.tombstone = null;
    // The core's inverse deletes the item again, and restores the nodes that were live below it
    // before, since that deletion marks them. It has none when a node the restore unmarked is not
    // below the item, as a deletion would not mark it again.
    const allBelow = unmarked.every((item) => subtree.includes(item));
    const inverse: Command_Serialize | null = !allBelow
      ? null
      : liveBelow.length === 0
        ? { type: "delete_item", id }
        : {
            type: "batch",
            commands: [
              { type: "delete_item", id },
              ...liveBelow.map((item): Command_Serialize => ({ type: "restore_item", id: item.id })),
            ],
          };
    return {
      changed: [{ type: "item", id }, ...unmarked.map((item): ChangedEntity => ({ type: "item", id: item.id }))],
      inverse,
    };
  }

  /**
   * Applies a `set_status`, `reorder_item`, `delete_item` or `restore_item`, as the core does inside
   * a batch too, and tells what it changed. A status change is checked against the allow-list of the
   * project's workflow from the status the item is shown with; a reorder puts the item right before
   * the neighbour above it, or right after the one below, gives it a rank as the core does (so an
   * item that is between its neighbours by rank already stays, and one put after a neighbour alone
   * is ranked one past it, whatever follows), and refuses a neighbour that is not another item of
   * the same project.
   */
  function applyItemCommand(command: Tagged): ChangedEntity[] {
    if (command.type === "delete_item" || command.type === "restore_item") {
      return deleteOrRestore(command.type, (command as unknown as { id: string }).id).changed;
    }
    if (command.type === "set_status") {
      const { id, status } = command as unknown as { id: string; status: string };
      const item = state.items.find((candidate) => candidate.id === id);
      const from = state.shownStatus.has(id) ? state.shownStatus.get(id) : item?.status;
      const project = state.projects.find((candidate) => candidate.id === projectOf(id));
      const transitions = state.workflows.find((candidate) => candidate.id === project?.workflow)?.transitions;
      if (
        transitions &&
        from &&
        from !== status &&
        !transitions.some(([source, target]) => source === from && target === status)
      ) {
        throw refusal(`invalid: the workflow does not allow moving from ${from} to ${status}`);
      }
      // Setting the status the item holds writes nothing and leaves its audit fields alone.
      if (item && item.status !== status) {
        item.status = status;
        stamp(item);
      }
      state.shownStatus.delete(id);
      return [{ type: "item", id }];
    }
    if (command.type === "reorder_item") {
      const { id, between } = command as unknown as { id: string; between: (string | null)[] };
      const at = state.items.findIndex((candidate) => candidate.id === id);
      if (at < 0) throw notFound("item", id);
      for (const other of between) {
        if (
          other !== null &&
          (other === id ||
            !state.items.some((item) => item.id === other) ||
            projectOf(other) !== projectOf(id))
        ) {
          throw refusal(`invalid: ${other} is not another item of the same project`);
        }
      }
      const [lower, upper] = between;
      const rankOf = (other: string | null) =>
        other === null ? null : Number(state.items.find((candidate) => candidate.id === other)?.rank);
      const [lowerRank, upperRank] = [rankOf(lower), rankOf(upper)];
      const held = Number(state.items[at].rank);
      // As in the core, an item that is between its neighbours by rank already is not written.
      if ((lowerRank === null || lowerRank < held) && (upperRank === null || held < upperRank)) {
        return [{ type: "item", id }];
      }
      const [item] = state.items.splice(at, 1);
      let to = at;
      if (upper) to = state.items.findIndex((candidate) => candidate.id === upper);
      else if (lower) to = state.items.findIndex((candidate) => candidate.id === lower) + 1;
      state.items.splice(to, 0, item);
      // The rank the core gives: halfway between two neighbours, one past the lower one, or one
      // before the upper one. Past a lower neighbour it takes no account of the items after it,
      // so the rank can be that of the next one. Neighbours of one rank leave no room: the ranks
      // of the fixtures are given again in their order.
      if (lowerRank !== null && upperRank !== null) {
        if (lowerRank < upperRank) item.rank = String((lowerRank + upperRank) / 2);
        else state.items.forEach((entry, index) => (entry.rank = String(80 + index)));
      } else if (lowerRank !== null) {
        item.rank = String(lowerRank + 1);
      } else if (upperRank !== null) {
        item.rank = String(upperRank - 1);
      }
      return [{ type: "item", id }];
    }
    throw new Error(`unexpected command ${command.type} in a batch`);
  }

  /** Sends `core-changed` for a change the core made, and answers what `core_execute` answers. */
  /** The project or item a command writes, refused as the core refuses a missing or deleted one. */
  function liveNode(id: string): Node_Serialize {
    const found = state.items.find((item) => item.id === id) ?? state.projects.find((project) => project.id === id);
    if (!found) throw notFound("node", id);
    if (found.tombstone) throw refusal(`invalid: item ${id} is deleted`);
    return found;
  }

  const changedNode = (id: string): ChangedEntity =>
    state.projects.some((project) => project.id === id) ? { type: "project", id } : { type: "item", id };

  /** Writes the reference of `AddAttachment`; content the node holds changes nothing. */
  async function addReference(
    target: Node_Serialize,
    added: { sha256: string; file_name: string; media_type: string; size: number },
  ): Promise<Executed_Serialize> {
    if (target.attachments.some((held) => held.sha256 === added.sha256)) {
      version += 1;
      return executed(version, []);
    }
    target.attachments = [...target.attachments, { ...added, added_by: PERSON, added_at: Date.now() }];
    return await sendChange([changedNode(target.id)], {
      type: "remove_attachment",
      node: target.id,
      sha256: added.sha256,
    });
  }

  /** As the shell's `attachment_add`: `Core::store_blob` with its limit, then `AddAttachment`. */
  async function attachFile({ node: id, path }: { node: string; path: string }) {
    const file_name = path.split(/[\\/]/).pop() ?? path;
    const file = state.files.get(path) ?? { size: 1200, content: file_name };
    if (file.size > MAX_ATTACHMENT_BYTES) {
      throw refusal(`invalid: the file is larger than the ${MAX_ATTACHMENT_BYTES} bytes an attachment can have`);
    }
    const sha256 = contentHash(file.content);
    state.missingContent.delete(sha256);
    return await addReference(liveNode(id), {
      sha256,
      file_name,
      media_type: "application/octet-stream",
      size: file.size,
    });
  }

  /** As the shell refuses to open what the system may run. */
  function openedType({ node: id, sha256 }: { node: string; sha256: string }) {
    const name = liveNode(id).attachments.find((held) => held.sha256 === sha256)?.file_name;
    if (name === undefined) return;
    const ending = /\.([^.]*)$/.exec(name.replace(/[. ]+$/, ""))?.[1];
    if (ending !== undefined && OPENED_TYPES.has(ending.toLowerCase())) return;
    const refused = ending === undefined ? "a file without a type" : `.${ending} files`;
    throw refusal(`invalid: Keel does not open ${refused}, which may run a program. Use Save as… to keep a copy`);
  }

  /** As the shell finds the content `attachment_open` and `attachment_save` read. */
  function attachedContent({ node: id, sha256 }: { node: string; sha256: string }) {
    if (!liveNode(id).attachments.some((held) => held.sha256 === sha256)) throw notFound("attachment", sha256);
    if (state.missingContent.has(sha256)) throw notFound("attachment content", sha256);
  }

  async function sendChange(
    entities: ChangedEntity[],
    inverse: Command_Serialize | null = null,
  ): Promise<Executed_Serialize> {
    version += 1;
    const answer = executed(version, entities, inverse);
    await emit("core-changed", {
      command_id: answer.command_id,
      entities,
      version: answer.version,
    });
    return answer;
  }

  return {
    calls,
    state,
    /**
     * Sends `core-changed` as the shell does for a change the app did not make: with `entities`,
     * or with none and no command, which asks every view to refresh.
     */
    async emitChange(entities: ChangedEntity[] = []) {
      version += 1;
      await emit("core-changed", {
        command_id: entities.length > 0 ? `c${version}` : null,
        entities,
        version: version.toString(16).padStart(2, "0"),
      });
    },
    /** The calls of one kind of command or query, as `core_query:items`. */
    callsOf(key: string): Call[] {
      const [command, type] = key.split(":");
      return calls.filter((call) => {
        if (call.command !== command) return false;
        if (type === undefined) return true;
        const argument = command === "core_query" ? "query" : "command";
        return (call.payload as Record<string, Tagged>)[argument]?.type === type;
      });
    },
  };
}
