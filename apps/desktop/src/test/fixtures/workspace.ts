// The one workspace every screenshot test renders: fixed IDs, keys, dates and ranks, so that the
// pixels of a view depend on this file and on the code under test, never on the clock or on chance.
import type { FieldDef_Serialize, Node_Serialize, SavedView_Serialize } from "@/lib/bindings.gen";
import {
  type installMockCore,
  field,
  node,
  PERSON,
  person,
  savedView,
  workflow,
} from "@/test/mock-core";

type Shell = ReturnType<typeof installMockCore>;

/** The moment a screenshot test sees as "now": noon, local time, so no time zone moves the day. */
export const SCREENSHOT_NOW = new Date(2026, 5, 15, 12, 0, 0);

/** When the fixtures were created and last changed: a fixed instant in the days before `SCREENSHOT_NOW`. */
const STAMP = Date.UTC(2026, 5, 10, 9, 30, 0);

/** An ID in the form of the core's UUIDv7s, with a number that tells the fixtures apart. */
const id = (n: number) => `018f0000-0000-7000-8000-${n.toString(16).padStart(12, "0")}`;

export const ADA = id(2);
export const GRACE = id(3);
export const ALAN = id(4);

export const KEEL = id(0x10);
export const WEBSITE = id(0x11);

export const WORKFLOW = id(0x20);
export const TODO = id(0x21);
export const DOING = id(0x22);
export const REVIEW = id(0x23);
export const DONE = id(0x24);

export const AREA = id(0x30);

/** The saved views of the workspace, in the order of the sidebar. */
export const OPEN_VIEW = id(0x40);
export const DUE_VIEW = id(0x41);

/** The items of the project `KEEL`, by the number in their key. */
export const ITEM = {
  launch: id(0x101),
  columns: id(0x102),
  guide: id(0x103),
  picker: id(0x104),
  views: id(0x105),
  shortcuts: id(0x106),
  collect: id(0x107),
  gantt: id(0x108),
  docs: id(0x109),
  triage: id(0x10a),
} as const;

/** The item whose detail panel the screenshots open, with a parent, a child, a description and field values. */
export const DETAIL_ITEM = ITEM.guide;

/** The Markdown description of an item, by ID; an item that is not here has none. */
export const DESCRIPTIONS = new Map<string, string>([
  [
    DETAIL_ITEM,
    [
      "Explain how a workspace written by an older Keel is opened, and what the user has to do.",
      "",
      "- Describe the read-only mode for newer documents",
      "- Show the **backup** step before the first write",
      "- Link the changelog of the release",
    ].join("\n"),
  ],
]);

type Seed = {
  key: number;
  id: string;
  kind: "epic" | "task" | "subtask";
  title: string;
  status: string;
  priority: Node_Serialize["priority"];
  assignees: string[];
  start: string | null;
  due: string | null;
  parent?: string;
};

const ITEMS: Seed[] = [
  { key: 1, id: ITEM.launch, kind: "epic", title: "Launch the first release", status: DOING, priority: "high", assignees: [ADA], start: "2026-06-01", due: "2026-07-31" },
  { key: 2, id: ITEM.columns, kind: "task", title: "Design the board columns", status: DONE, priority: "medium", assignees: [GRACE], start: "2026-06-02", due: "2026-06-12", parent: ITEM.launch },
  { key: 3, id: ITEM.guide, kind: "task", title: "Write the migration guide", status: DOING, priority: "urgent", assignees: [ADA, GRACE], start: "2026-06-10", due: "2026-06-20", parent: ITEM.launch },
  { key: 4, id: ITEM.picker, kind: "task", title: "Fix the date picker on small windows", status: TODO, priority: "high", assignees: [ALAN], start: null, due: "2026-06-25", parent: ITEM.launch },
  { key: 5, id: ITEM.views, kind: "task", title: "Review the saved view model", status: REVIEW, priority: "medium", assignees: [PERSON], start: null, due: "2026-07-01" },
  { key: 6, id: ITEM.shortcuts, kind: "task", title: "Add keyboard shortcuts to the list", status: TODO, priority: "low", assignees: [], start: null, due: null },
  { key: 7, id: ITEM.collect, kind: "subtask", title: "Collect the shortcut list", status: DONE, priority: null, assignees: [ALAN], start: null, due: null, parent: ITEM.guide },
  { key: 8, id: ITEM.gantt, kind: "task", title: "Plan the Gantt prototype", status: TODO, priority: null, assignees: [ALAN], start: "2026-08-03", due: "2026-08-15" },
  { key: 9, id: ITEM.docs, kind: "task", title: "Update the contributor docs", status: REVIEW, priority: "low", assignees: [GRACE], start: null, due: "2026-06-30" },
  { key: 10, id: ITEM.triage, kind: "task", title: "Triage new reports", status: DOING, priority: "medium", assignees: [ADA], start: null, due: "2026-06-14" },
];

/** Gives `state` the workspace: two projects (one empty), a workflow, people, custom fields, items and saved views. */
export function seedWorkspace(shell: Shell): void {
  const { state } = shell;
  const audit = { created_at: STAMP, created_by: PERSON, updated_at: STAMP, updated_by: PERSON };

  const workspace = state.workspaces[0];
  if (workspace) workspace.name = "Studio";

  state.people.push(
    { ...person(PERSON, "Me"), audit },
    { ...person(ADA, "Ada Lovelace"), audit },
    { ...person(GRACE, "Grace Hopper"), audit },
    { ...person(ALAN, "Alan Turing"), audit },
  );

  state.workflows.push({
    ...workflow(WORKFLOW, [
      { id: TODO, name: "To do", category: "todo", color: "#6b7280" },
      { id: DOING, name: "In progress", category: "in_progress", color: "#3b82f6" },
      { id: REVIEW, name: "In review", category: "in_progress", color: "#a855f7" },
      { id: DONE, name: "Done", category: "done", color: "#22c55e" },
    ]),
    audit,
  });

  const fields: FieldDef_Serialize[] = [
    { ...field(AREA, "Area", "single_select", ["Core", "Desktop", "Docs"]), audit },
  ];
  state.fields.push(...fields);

  const keel = node(KEEL, "project", "KEEL", "Keel");
  keel.workflow = WORKFLOW;
  keel.enabled_fields = fields.map((definition) => definition.id);
  keel.rank = "1";
  const website = node(WEBSITE, "project", "WEB", "Website");
  website.workflow = WORKFLOW;
  website.rank = "2";
  state.projects.push({ ...keel, audit }, { ...website, audit });

  for (const seed of ITEMS) {
    const item = node(seed.id, seed.kind, `KEEL-${seed.key}`, seed.title);
    item.status = seed.status;
    item.priority = seed.priority;
    item.assignees = seed.assignees;
    item.start_date = seed.start;
    item.due_date = seed.due;
    item.rank = String(seed.key);
    item.audit = audit;
    state.items.push(item);
    state.itemProjects.set(seed.id, KEEL);
    if (seed.parent) state.parents.set(seed.id, seed.parent);
  }

  const detail = state.items.find((item) => item.id === DETAIL_ITEM);
  if (detail) {
    detail.field_values[AREA] = { type: "single_select", value: `${AREA}-o3` };
  }

  const views: SavedView_Serialize[] = [
    savedView(OPEN_VIEW, "Open items", { rank: "1", audit }),
    savedView(DUE_VIEW, "Due this month", { rank: "2", audit }),
  ];
  state.views.push(...views);
}
