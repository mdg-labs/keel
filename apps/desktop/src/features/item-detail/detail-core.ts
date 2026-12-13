import { emit } from "@tauri-apps/api/event";
import { mockIPC } from "@tauri-apps/api/mocks";
import type {
  ChangedEntity,
  CommandError,
  Command_Serialize,
  Executed_Serialize,
  Node_Serialize,
  Person_Serialize,
  Query_Serialize,
  QueryResult_Serialize,
  Workflow_Serialize,
} from "@/lib/bindings.gen";
import { workspaceInfo } from "@/test/mock-core";

type Call = { command: string; payload: unknown };

/**
 * An in-memory stand-in for the shell that answers what the item panel and the list read and
 * write: `get_item`, `get_project`, `items`, `list_*`, and `update_item`, `set_status` and
 * `set_assignees`, which change the fixtures and send `core-changed` as the shell does. Install it
 * after `clearMocks()` of the previous test and before rendering.
 */
export function installDetailCore() {
  const calls: Call[] = [];
  let version = 0;
  const state = {
    projects: [] as Node_Serialize[],
    items: [] as Node_Serialize[],
    people: [] as Person_Serialize[],
    workflows: [] as Workflow_Serialize[],
    /** What the next command of this type is refused with, once. */
    refuseNext: new Map<string, CommandError>(),
    /** What the next `core_query` of this type fails with, once. */
    failNextQuery: new Map<string, CommandError>(),
    /** A query of this type, or `workspace_info`, waits for its gate before it answers. */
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
    if (command === "core_query") {
      return answer((payload as { query: Query_Serialize }).query);
    }
    if (command === "core_execute") {
      return execute((payload as { command: Command_Serialize }).command);
    }
    throw new Error(`unexpected command ${command}`);
  }

  async function answer(query: Query_Serialize): Promise<QueryResult_Serialize> {
    await state.gates.get(query.type);
    const failure = state.failNextQuery.get(query.type);
    if (failure) {
      state.failNextQuery.delete(query.type);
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
        return {
          type: "item",
          value: item
            ? {
                node: item,
                parent: "p1",
                shown_status: item.status ?? null,
                project: "p1",
                description: "",
              }
            : null,
        };
      }
      case "items":
        return {
          type: "items",
          value: {
            rows: state.items.map((item) => ({
              node: item,
              shown_status: item.status ?? null,
              shown_parent: "p1",
              project: "p1",
            })),
            total: state.items.length,
          },
        };
      default:
        throw new Error(`unexpected query ${query.type}`);
    }
  }

  async function execute(command: Command_Serialize): Promise<Executed_Serialize> {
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
      default:
        throw new Error(`unexpected command ${command.type}`);
    }
  }

  async function changed(entities: ChangedEntity[]): Promise<Executed_Serialize> {
    const answered = await sendChange(entities);
    return {
      command_id: answered.commandId,
      change: { peer: "1", counter: version },
      version: answered.version,
      created: [],
      changed: entities,
      inverse: null,
    };
  }

  async function sendChange(entities: ChangedEntity[]) {
    version += 1;
    const commandId = `c${version}`;
    const hex = version.toString(16).padStart(2, "0");
    await emit("core-changed", { command_id: commandId, entities, version: hex });
    return { commandId, version: hex };
  }

  return {
    calls,
    state,
    /** `core-changed` for a change the app did not make. */
    async emitChange(entities: ChangedEntity[]) {
      await sendChange(entities);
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
