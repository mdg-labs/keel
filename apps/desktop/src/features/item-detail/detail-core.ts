import { emit } from "@tauri-apps/api/event";
import { mockIPC } from "@tauri-apps/api/mocks";
import type {
  ChangedEntity,
  CommandError,
  Command_Serialize,
  Executed_Serialize,
  FieldDef_Serialize,
  HistoryEntry_Serialize,
  ItemRow_Serialize,
  Node_Serialize,
  Person_Serialize,
  Query_Serialize,
  QueryResult_Serialize,
  Workflow_Serialize,
} from "@/lib/bindings.gen";
import { resetWorkspaceReadOnly } from "@/lib/core";
import { itemMarkers, node, unreadableFields, workspaceInfo } from "@/test/mock-core";

type Call = { command: string; payload: unknown };

/**
 * An in-memory stand-in for the shell that answers what the item panel and the list read and
 * write: `get_item`, `get_project`, `items`, `list_children`, `list_*` (the dependency list always empty), `history` (from `state.histories`) and `update_item`,
 * `set_status`, `set_assignees`, `set_field_value`, `set_description` (with its inverse), `move_item` and `create_item`, which change the fixtures and send
 * `core-changed` as the shell does. The order of `items` is the order of the siblings; an item is
 * under `state.parents` of its ID, or under the project `p1`. Install it after `clearMocks()` of
 * the previous test and before rendering.
 */
export function installDetailCore() {
  resetWorkspaceReadOnly();
  const calls: Call[] = [];
  let version = 0;
  const state = {
    projects: [] as Node_Serialize[],
    items: [] as Node_Serialize[],
    /** The node an item is under, by item ID; an item that is not here is under `p1`. */
    parents: new Map<string, string>(),
    fields: [] as FieldDef_Serialize[],
    people: [] as Person_Serialize[],
    workflows: [] as Workflow_Serialize[],
    /** The Markdown description of an item, by item ID; an item that is not here has none. */
    descriptions: new Map<string, string>(),
    /** The entries of the history of a node, by node ID, newest first; `history` pages through them. */
    histories: new Map<string, HistoryEntry_Serialize[]>(),
    /** What the next command of this type is refused with, once. */
    refuseNext: new Map<string, CommandError>(),
    /** What the next `core_query` of this type fails with, once; `get_item:<id>` for that one's read only. */
    failNextQuery: new Map<string, CommandError>(),
    /** A command of this type waits for its gate before it runs. */
    commandGates: new Map<string, Promise<void>>(),
    /** A command of this type has run and sent `core-changed`, and waits for its gate before it answers. */
    ackGates: new Map<string, Promise<void>>(),
    /** A `get_item` read computes its answer at once and waits for this gate before it gives it: a read that finishes late. */
    lateGates: new Map<string, Promise<void>>(),
    /**
     * The `unreadable_fields` `get_item` answers for an item, by item ID, in place of the mock's
     * reading of its values (`unreadableFields`): the core's answer, which a test sets by hand.
     */
    unreadable: new Map<string, string[]>(),
    /** The `updated_at` a write of a description gives the item: a clock a test moves, back as well. */
    updatedAt: 1_000,
    /** No `core-changed` is sent while this is set. */
    suppressEvents: false,
    /** A query of this type (or `get_item:<id>` for one item), or `workspace_info`, waits for its gate before it answers. */
    gates: new Map<string, Promise<void>>(),
  };

  mockIPC(
    async (command, payload) => JSON.parse(JSON.stringify((await respond(command, payload)) ?? null)),
    { shouldMockEvents: true },
  );

  async function respond(command: string, payload: unknown): Promise<unknown> {
    calls.push({ command, payload });
    if (command === "workspace_info") {
      await state.gates.get("workspace_info");
      return workspaceInfo();
    }
    if (command === "workspace_open") return workspaceInfo();
    if (command === "core_query") {
      return answer((payload as { query: Query_Serialize }).query);
    }
    if (command === "core_execute") {
      return execute((payload as { command: Command_Serialize }).command);
    }
    throw new Error(`unexpected command ${command}`);
  }

  const parentOf = (id: string) => state.parents.get(id) ?? "p1";
  const row = (item: Node_Serialize): ItemRow_Serialize => ({
    node: item,
    shown_status: item.status ?? null,
    shown_parent: parentOf(item.id),
    project: "p1",
  });

  async function answer(query: Query_Serialize): Promise<QueryResult_Serialize> {
    const own = "id" in query ? `${query.type}:${query.id}` : query.type;
    await (state.gates.get(own) ?? state.gates.get(query.type));
    const failureKey = state.failNextQuery.has(own) ? own : query.type;
    const failure = state.failNextQuery.get(failureKey);
    if (failure) {
      state.failNextQuery.delete(failureKey);
      throw failure;
    }
    switch (query.type) {
      case "list_projects":
        return { type: "projects", value: state.projects };
      case "get_project":
        return {
          type: "project",
          value: state.projects.find((project) => project.id === query.id) ?? null,
        };
      case "list_people":
        return { type: "people", value: state.people };
      case "list_workflows":
        return { type: "workflows", value: state.workflows };
      case "get_item": {
        const item = state.items.find((candidate) => candidate.id === query.id);
        const value: QueryResult_Serialize = {
          type: "item",
          value: item
            ? JSON.parse(
                JSON.stringify({
                  node: item,
                  parent: parentOf(item.id),
                  shown_status: item.status ?? null,
                  project: "p1",
                  description: state.descriptions.get(item.id) ?? "",
                  unreadable_fields: state.unreadable.get(item.id) ?? unreadableFields(item, state.fields),
                  version: version.toString(16).padStart(2, "0"),
                }),
              )
            : null,
        };
        await state.lateGates.get("get_item");
        return value;
      }
      case "items":
        return {
          type: "items",
          value: { rows: state.items.map(row), total: state.items.length },
        };
      case "list_children": {
        const rows = state.items.filter((item) => parentOf(item.id) === query.parent).map(row);
        return { type: "items", value: { rows, total: rows.length } };
      }
      case "list_fields":
        return { type: "fields", value: state.fields };
      // The dependencies section reads them; this core has none (the dependency tests use `installMockCore`).
      case "list_dependencies":
        return { type: "dependencies", value: { dependencies: [], unreadable: [] } };
      case "markers":
        return {
          type: "markers",
          value: itemMarkers(
            { items: state.items, projects: state.projects, fields: state.fields, parentOf, projectOf: () => "p1" },
            query.nodes ?? [],
          ),
        };
      case "history": {
        const entries = query.entity.type === "node" ? (state.histories.get(query.entity.id) ?? []) : [];
        const { limit, offset } = query.page ?? { limit: 50, offset: 0 };
        return {
          type: "history",
          value: { entries: entries.slice(offset, offset + limit), total: entries.length },
        };
      }
      default:
        throw new Error(`unexpected query ${query.type}`);
    }
  }

  async function execute(command: Command_Serialize): Promise<Executed_Serialize> {
    await state.commandGates.get(command.type);
    const executed = await perform(command);
    await state.ackGates.get(command.type);
    return executed;
  }

  /** Makes the description of an item `text` and marks the item as updated, as the core does. */
  function describe(item: Node_Serialize, text: string) {
    state.descriptions.set(item.id, text);
    item.audit = { ...item.audit, updated_at: state.updatedAt };
  }

  async function perform(command: Command_Serialize): Promise<Executed_Serialize> {
    const refusal = state.refuseNext.get(command.type);
    if (refusal) {
      state.refuseNext.delete(command.type);
      throw refusal;
    }
    switch (command.type) {
      case "update_item": {
        const item = state.items.find((candidate) => candidate.id === command.id);
        if (!item) throw new Error("no such item");
        if (command.title) item.title = command.title;
        for (const field of ["start_date", "due_date", "priority"] as const) {
          const patch = command[field];
          if (!patch) continue;
          if (patch.type === "set") Object.assign(item, { [field]: patch.value });
          if (patch.type === "clear") Object.assign(item, { [field]: null });
        }
        return changed([{ type: "item", id: item.id }]);
      }
      case "set_status": {
        const item = state.items.find((candidate) => candidate.id === command.id);
        if (!item) throw new Error("no such item");
        item.status = command.status;
        return changed([{ type: "item", id: item.id }]);
      }
      case "set_assignees": {
        const item = state.items.find((candidate) => candidate.id === command.id);
        if (!item) throw new Error("no such item");
        item.assignees = command.persons;
        return changed([{ type: "item", id: item.id }]);
      }
      case "set_field_value": {
        const item = state.items.find((candidate) => candidate.id === command.item);
        const definition = state.fields.find((candidate) => candidate.id === command.field);
        if (!item || !definition) throw new Error("no such item or field");
        const cleared = command.value === undefined || command.value === null;
        if (cleared && definition.required && item.field_values[definition.id] != null) {
          throw {
            kind: "validation",
            message: `invalid: field ${definition.id} is required and needs a value`,
          } satisfies CommandError;
        }
        if (cleared) delete item.field_values[definition.id];
        else item.field_values[definition.id] = { type: definition.field_type, value: command.value };
        return changed([{ type: "item", id: item.id }]);
      }
      case "set_description": {
        const item = state.items.find((candidate) => candidate.id === command.id);
        if (!item) throw new Error("no such item");
        const held = state.descriptions.get(command.id) ?? "";
        describe(item, command.text);
        return changed([{ type: "item", id: command.id }], {
          type: "set_description",
          id: command.id,
          text: held,
        });
      }
      case "move_item": {
        const at = state.items.findIndex((candidate) => candidate.id === command.id);
        const [item] = at < 0 ? [] : state.items.splice(at, 1);
        if (!item) throw new Error("no such item");
        state.parents.set(item.id, command.new_parent);
        const { place } = command;
        const siblings = state.items.filter((candidate) => parentOf(candidate.id) === command.new_parent);
        const before =
          place.type === "first"
            ? siblings[0]
            : place.type === "after"
              ? siblings[siblings.findIndex((sibling) => sibling.id === place.value) + 1]
              : undefined;
        const index = before ? state.items.indexOf(before) : state.items.length;
        state.items.splice(index, 0, item);
        return changed([{ type: "item", id: item.id }]);
      }
      case "create_item": {
        const id = `n${state.items.length + 1}`;
        const item = node(id, command.kind, `KEEL-${state.items.length + 100}`, command.title);
        item.status = command.status ?? null;
        state.items.push(item);
        state.parents.set(id, command.parent);
        return changed([{ type: "item", id }]);
      }
      default:
        throw new Error(`unexpected command ${command.type}`);
    }
  }

  async function changed(
    entities: ChangedEntity[],
    inverse: Command_Serialize | null = null,
  ): Promise<Executed_Serialize> {
    const answered = await sendChange(entities);
    return {
      command_id: answered.commandId,
      change: { peer: "1", counter: version },
      version: answered.version,
      created: [],
      changed: entities,
      inverse,
    };
  }

  async function sendChange(entities: ChangedEntity[]) {
    version += 1;
    if (state.suppressEvents) return { commandId: `c${version}`, version: version.toString(16).padStart(2, "0") };
    const commandId = `c${version}`;
    const hex = version.toString(16).padStart(2, "0");
    await emit("core-changed", { command_id: commandId, entities, version: hex });
    return { commandId, version: hex };
  }

  return {
    calls,
    state,
    /**
     * `core-changed` for a change the app did not make. Without `entities` it is the event of a
     * change that is not itemised (another process's, taken in by the core): no command, no
     * entities, which asks every view to refresh.
     */
    async emitChange(entities: ChangedEntity[] = []) {
      if (entities.length > 0) {
        await sendChange(entities);
        return;
      }
      version += 1;
      if (state.suppressEvents) return;
      await emit("core-changed", {
        command_id: null,
        entities,
        version: version.toString(16).padStart(2, "0"),
      });
    },
    /** The description of the item is now `text`, written by someone else: `core-changed` follows, as for any change. */
    async changeDescription(id: string, text: string) {
      const item = state.items.find((candidate) => candidate.id === id);
      if (!item) throw new Error("no such item");
      describe(item, text);
      await sendChange([{ type: "item", id }]);
    },
    /** The commands of one type that were executed, in order. */
    commandsOf(type: string): Command_Serialize[] {
      return calls
        .filter((call) => call.command === "core_execute")
        .map((call) => (call.payload as { command: Command_Serialize }).command)
        .filter((command) => command.type === type);
    },
    queriesOf(type: string): Query_Serialize[] {
      return calls
        .filter((call) => call.command === "core_query")
        .map((call) => (call.payload as { query: Query_Serialize }).query)
        .filter((query) => query.type === type);
    },
  };
}
