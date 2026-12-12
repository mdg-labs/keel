import { emit } from "@tauri-apps/api/event";
import { mockIPC } from "@tauri-apps/api/mocks";
import type {
  ChangedEntity,
  CommandError,
  Executed_Serialize,
  KeelError,
  NodeKind,
  Node_Serialize,
  Person_Serialize,
  QueryResult_Serialize,
  Status_Serialize,
  WorkspaceInfo_Serialize,
  Workflow_Serialize,
} from "@/lib/bindings.gen";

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

/** The answer of `workspace_info`. */
export function workspaceInfo(readOnly = false): WorkspaceInfo_Serialize {
  return {
    workspace: { id: "w1", name: "My workspace", schema_version: 2, audit },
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

export type Call = { command: string; payload: unknown };

/** A command or query as the shell reads it: a tag, and the fields its variant requires. */
type Tagged = { type: string } & Record<string, unknown>;

/**
 * Tauri rejects a call whose argument does not deserialize with a plain string. The core's
 * variants require these fields (the others are optional and default); a variant that is not
 * here is one the mock does not answer.
 */
const REQUIRED: Record<string, string[]> = {
  create_project: ["name", "key_prefix"],
  create_item: ["kind", "parent", "title"],
  update_item: ["id"],
  list_projects: [],
  list_people: [],
  list_workflows: [],
  items: [],
};

function read(argument: unknown, name: "command" | "query"): Tagged {
  const value = (argument as Record<string, unknown>)[name] as Tagged | undefined;
  const required = value && typeof value.type === "string" ? REQUIRED[value.type] : undefined;
  if (!value || !required) {
    throw `invalid args \`${name}\` for command: unknown variant \`${String(value?.type)}\``;
  }
  const missing = required.filter((field) => !(field in value));
  if (missing.length > 0) {
    throw `invalid args \`${name}\` for command: missing field \`${missing[0]}\``;
  }
  return value;
}

/** Makes a call fail the way the shell does: it rejects with the serialized error, an object. */
export function refuse(error: CommandError | KeelError) {
  return () => {
    throw error;
  };
}

/** What the core answers after a command that wrote `changed`. */
function executed(version: number, changed: ChangedEntity[]): Executed_Serialize {
  return {
    command_id: `c${version}`,
    change: changed.length > 0 ? { peer: "1", counter: version } : null,
    version: version.toString(16).padStart(2, "0"),
    created: changed,
    changed,
    inverse: null,
  };
}

/**
 * Installs `mockIPC` with an in-memory stand-in for the shell: `core_query` and `core_execute`
 * answer from `projects` and `items`, and a command that wrote something sends `core-changed`
 * with the entities it wrote, as the shell does. Install it after `clearMocks()` of the previous
 * test and before rendering.
 */
export function installMockCore(options: { readOnly?: boolean } = {}) {
  const calls: Call[] = [];
  let version = 0;
  const state = {
    /** The fixtures `list_projects` answers from and `create_project` adds to. */
    projects: [] as Node_Serialize[],
    /** The fixtures `items` answers from (the page asked for) and `create_item` and `update_item` change. */
    items: [] as Node_Serialize[],
    /** The fixtures `list_people` answers from. */
    people: [] as Person_Serialize[],
    /** The fixtures `list_workflows` answers from. */
    workflows: [] as Workflow_Serialize[],
    /** The status an item is shown with when that is not its stored one, by item ID. */
    shownStatus: new Map<string, string | null>(),
    /** The match count the `items` answers report instead of the number of rows. */
    itemsTotal: null as number | null,
    /**
     * What the next call answers instead, once, by command name; `core_query` and `core_execute`
     * are told apart by the type of the query or command (`core_query:items`).
     */
    failNext: new Map<string, () => never>(),
    /** A call waits for its gate before it answers; keyed like `failNext`. */
    gates: new Map<string, Promise<void>>(),
    /** The answer of the next `list_projects` of another kind, once. */
    wrongAnswer: null as QueryResult_Serialize | null,
    /**
     * Starting failed with this error. As in the shell, it answers every `workspace_info` until
     * one asks to retry after the cause is gone (`startupFixed`).
     */
    startupError: null as CommandError | null,
    startupFixed: false,
  };

  mockIPC(
    async (command, payload) => {
      // The answer crosses the IPC boundary as JSON: a client never gets the fixtures themselves.
      return JSON.parse(JSON.stringify((await respond(command, payload)) ?? null));
    },
    { shouldMockEvents: true },
  );

  async function respond(command: string, payload: unknown): Promise<unknown> {
    calls.push({ command, payload });
    const tagged =
      command === "core_execute"
        ? read(payload, "command")
        : command === "core_query"
          ? read(payload, "query")
          : null;
    const key = tagged ? `${command}:${tagged.type}` : command;
    await state.gates.get(key);
    const failure = state.failNext.get(key);
    if (failure) {
      state.failNext.delete(key);
      failure();
    }
    switch (key) {
      case "app_info":
        return { name: "Keel", version: "0.0.0" };
      case "workspace_info": {
        const { retry } = payload as { retry: boolean };
        if (state.startupError) {
          if (retry && state.startupFixed) state.startupError = null;
          else throw state.startupError;
        }
        return workspaceInfo(options.readOnly);
      }
      case "core_query:list_projects": {
        if (state.wrongAnswer) {
          const answer = state.wrongAnswer;
          state.wrongAnswer = null;
          return answer;
        }
        return { type: "projects", value: state.projects } satisfies QueryResult_Serialize;
      }
      case "core_query:list_people":
        return { type: "people", value: state.people } satisfies QueryResult_Serialize;
      case "core_query:list_workflows":
        return { type: "workflows", value: state.workflows } satisfies QueryResult_Serialize;
      case "core_query:items": {
        const { page } = tagged as unknown as { page?: { limit?: number; offset?: number } };
        const offset = page?.offset ?? 0;
        const limit = page?.limit ?? state.items.length;
        return {
          type: "items",
          value: {
            rows: state.items.slice(offset, offset + limit).map((item) => ({
              node: item,
              shown_status: state.shownStatus.has(item.id)
                ? (state.shownStatus.get(item.id) ?? null)
                : item.status,
              shown_parent: "p1",
              project: "p1",
            })),
            total: state.itemsTotal ?? state.items.length,
          },
        } satisfies QueryResult_Serialize;
      }
      case "core_execute:create_project": {
        const { name, key_prefix } = tagged as unknown as { name: string; key_prefix: string };
        const id = `p${state.projects.length + 1}`;
        state.projects.push(node(id, "project", key_prefix, name));
        return await sendChange([{ type: "project", id }]);
      }
      case "core_execute:create_item": {
        const { title, parent } = tagged as unknown as { title: string; parent: string };
        const id = `i${state.items.length + 1}`;
        state.items.push(node(id, "task", `${parent}-${state.items.length + 1}`, title));
        return await sendChange([{ type: "item", id }]);
      }
      case "core_execute:update_item": {
        const { id, title } = tagged as unknown as { id: string; title?: string };
        const item = state.items.find((candidate) => candidate.id === id);
        if (item && title) item.title = title;
        return await sendChange([{ type: "item", id }]);
      }
      default:
        throw new Error(`unexpected command ${key}`);
    }
  }

  /** Sends `core-changed` for a change the core made, and answers what `core_execute` answers. */
  async function sendChange(entities: ChangedEntity[]): Promise<Executed_Serialize> {
    version += 1;
    const answer = executed(version, entities);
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
