import type {
  FieldChange_Serialize,
  FieldDef_Serialize,
  HistoryEntry_Serialize,
  JsonValue,
  Person_Serialize,
  SizeDelta,
  Workflow_Serialize,
} from "@/lib/bindings.gen";
import { field, PERSON, person, workflow } from "@/test/mock-core";
import { type HistoryNames, makeNames, type NameSources } from "./use-history-names";

export const ADA = "018f0000-0000-7000-8000-0000000000a1";
export const GONE = "018f0000-0000-7000-8000-0000000000a2";
export const STRANGER = "018f0000-0000-7000-8000-0000000000a3";
export const SYSTEM = "00000000-0000-7000-8000-000000000000";

export const TODO = "s-todo";
export const DOING = "s-doing";
export const LEGACY = "s-legacy";

/** A workflow whose status "Legacy" was deleted, and the statuses of a second one. */
export function workflows(): Workflow_Serialize[] {
  const flow = workflow("w1", [
    { id: TODO, name: "To do", category: "todo", color: "#6b7280" },
    { id: DOING, name: "In progress", category: "in_progress", color: "#3b82f6" },
    { id: LEGACY, name: "Legacy", category: "todo", color: "#6b7280" },
  ]);
  flow.statuses[2]!.tombstone = { deleted_at: 0, deleted_by: PERSON };
  return [flow];
}

export function people(): Person_Serialize[] {
  return [person(PERSON, "Me"), person(ADA, "Ada Lovelace"), person(GONE, "Gone Person", true)];
}

/** A single select with a deleted option, plus a number, a url, a text, a date and a checkbox. */
export function fields(): FieldDef_Serialize[] {
  const size = field("f-size", "Size", "single_select", ["Large", "Small"]);
  size.options[1]!.tombstone = { deleted_at: 0, deleted_by: PERSON };
  return [
    size,
    field("f-tags", "Tags", "multi_select", ["Urgent", "Later"]),
    field("f-points", "Points", "number"),
    field("f-link", "Link", "url"),
    field("f-note", "Note", "text"),
    field("f-start", "Kickoff", "date"),
    field("f-ok", "Reviewed", "checkbox"),
    field("f-owner", "Owner", "person"),
  ];
}

/** Names resolved from lists that loaded, the way `useHistoryNames` builds them. */
export function readyNames(
  lists: { workflows?: Workflow_Serialize[]; people?: Person_Serialize[]; fields?: FieldDef_Serialize[] } = {},
): HistoryNames {
  const byId = <T extends { id: string }>(list: T[]) => new Map(list.map((entry) => [entry.id, entry]));
  const flows = lists.workflows ?? workflows();
  return makeNames({
    workflows: { state: "ready", byId: byId(flows) },
    statuses: { state: "ready", byId: byId(flows.flatMap((flow) => flow.statuses)) },
    people: { state: "ready", byId: byId(lists.people ?? people()) },
    fields: { state: "ready", byId: byId(lists.fields ?? fields()) },
  });
}

export function namesIn(state: "pending" | "failed"): HistoryNames {
  const source: NameSources[keyof NameSources] = { state };
  return makeNames({ workflows: source, statuses: source, people: source, fields: source } as NameSources);
}

/** A change of a value, as the core lists it. */
export function change(field: string, old: JsonValue, now: JsonValue): FieldChange_Serialize {
  return { field, old, new: now };
}

/** A change of a text, known only by its size. */
export function sized(field: string, delta: SizeDelta): FieldChange_Serialize {
  return { field, old: null, new: null, delta };
}

let counter = 0;

/** An entry of a node's history, made by a human in the app unless `overrides` say otherwise. */
export function entry(
  command: string,
  changes: FieldChange_Serialize[],
  overrides: Partial<HistoryEntry_Serialize> = {},
  node = "t1",
): HistoryEntry_Serialize {
  counter += 1;
  return {
    change: { peer: "1", counter, lamport: counter },
    command_id: `c${counter}`,
    ts: 1_700_000_000_000 + counter * 60_000,
    author: PERSON,
    author_kind: "human",
    client: "app",
    attribution: "commit",
    command,
    entity: { type: "node", id: node },
    changes,
    ...overrides,
  };
}
