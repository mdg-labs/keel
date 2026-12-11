import { type FormEvent, useCallback, useState } from "react";
import { AppVersion } from "@/components/app-version";
import { ThemeSwitch } from "@/components/theme-switch";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from "@/components/ui/empty";
import { Field, FieldLabel } from "@/components/ui/field";
import { Form } from "@/components/ui/form";
import { Input } from "@/components/ui/input";
import { Spinner } from "@/components/ui/spinner";
import {
  commands,
  type Node_Serialize,
  type Query_Deserialize,
  type WorkspaceInfo_Serialize,
} from "@/lib/bindings.gen";
import { ask, call, execute, type Failure, useAction, useCoreChanged, useLoaded } from "./call";

/** The most items one request asks for: the core's largest page (`MAX_PAGE_LIMIT`). */
const ITEM_PAGE_LIMIT = 1000;

function Loading({ label }: { label: string }) {
  return (
    <p className="flex items-center gap-2 text-muted-foreground text-sm">
      <Spinner aria-label={label} />
      {label}
    </p>
  );
}

function ErrorState({
  title,
  failure,
  onRetry,
}: {
  title: string;
  failure: Failure;
  onRetry?: () => void;
}) {
  return (
    <Alert variant="error">
      <AlertTitle>{title}</AlertTitle>
      <AlertDescription>
        <p>{failure.message}</p>
        {onRetry ? (
          <Button onClick={onRetry} size="sm" variant="outline">
            Try again
          </Button>
        ) : null}
      </AlertDescription>
    </Alert>
  );
}

/** The form errors of a write that was refused or failed, next to the form that sent it. */
function ActionError({ title, failure }: { title: string; failure: Failure | null }) {
  return failure ? <ErrorState failure={failure} title={title} /> : null;
}

function CreateProjectForm({ onCreated }: { onCreated: () => void }) {
  const [name, setName] = useState("");
  const [key, setKey] = useState("");
  const run = useCallback(
    (input: { name: string; keyPrefix: string }) =>
      execute({ type: "create_project", name: input.name, key_prefix: input.keyPrefix }),
    [],
  );
  const { start, pending, failure } = useAction(run);

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (await start({ name, keyPrefix: key })) {
      setName("");
      setKey("");
      onCreated();
    }
  }

  return (
    <Form onSubmit={(event) => void submit(event)}>
      <Field>
        <FieldLabel>Project name</FieldLabel>
        <Input
          name="project-name"
          onChange={(event) => setName(event.target.value)}
          type="text"
          value={name}
        />
      </Field>
      <Field>
        <FieldLabel>Project key</FieldLabel>
        <Input
          name="project-key"
          onChange={(event) => setKey(event.target.value)}
          placeholder="KEEL"
          type="text"
          value={key}
        />
      </Field>
      <Button loading={pending} type="submit">
        Create project
      </Button>
      <ActionError failure={failure} title="The project was not created" />
    </Form>
  );
}

function ProjectsPane({
  selectedId,
  onSelect,
  readOnly,
}: {
  selectedId: string | null;
  onSelect: (project: Node_Serialize) => void;
  readOnly: boolean;
}) {
  const load = useCallback(() => ask({ type: "list_projects" }, "projects"), []);
  const { state, reload } = useLoaded(load);
  useCoreChanged(reload);

  return (
    <section aria-labelledby="projects-heading">
      <h2 id="projects-heading">Projects</h2>
      {state.status === "loading" ? <Loading label="Loading projects" /> : null}
      {state.status === "error" ? (
        <ErrorState failure={state.failure} onRetry={reload} title="The projects could not be loaded" />
      ) : null}
      {state.status === "ready" && state.data.length === 0 ? (
        <Empty>
          <EmptyHeader>
            <EmptyTitle>No projects yet</EmptyTitle>
            <EmptyDescription>Create the first project below.</EmptyDescription>
          </EmptyHeader>
        </Empty>
      ) : null}
      {state.status === "ready" && state.data.length > 0 ? (
        <ul>
          {state.data.map((project) => (
            <li key={project.id}>
              <Button
                aria-pressed={project.id === selectedId}
                onClick={() => onSelect(project)}
                variant={project.id === selectedId ? "secondary" : "ghost"}
              >
                {project.key} {project.title}
              </Button>
            </li>
          ))}
        </ul>
      ) : null}
      {readOnly ? null : <CreateProjectForm onCreated={reload} />}
    </section>
  );
}

function CreateItemForm({ projectId, onCreated }: { projectId: string; onCreated: () => void }) {
  const [title, setTitle] = useState("");
  const run = useCallback(
    (input: string) =>
      execute({ type: "create_item", kind: "task", parent: projectId, title: input }),
    [projectId],
  );
  const { start, pending, failure } = useAction(run);

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (await start(title)) {
      setTitle("");
      onCreated();
    }
  }

  return (
    <Form onSubmit={(event) => void submit(event)}>
      <Field>
        <FieldLabel>Task title</FieldLabel>
        <Input
          name="item-title"
          onChange={(event) => setTitle(event.target.value)}
          type="text"
          value={title}
        />
      </Field>
      <Button loading={pending} type="submit">
        Create task
      </Button>
      <ActionError failure={failure} title="The task was not created" />
    </Form>
  );
}

function ItemRow({
  item,
  readOnly,
  onChanged,
}: {
  item: Node_Serialize;
  readOnly: boolean;
  onChanged: () => void;
}) {
  const [editing, setEditing] = useState(false);
  const [title, setTitle] = useState(item.title);
  const run = useCallback(
    (input: string) => execute({ type: "update_item", id: item.id, title: input }),
    [item.id],
  );
  const { start, pending, failure, clear } = useAction(run);

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (await start(title)) {
      setEditing(false);
      onChanged();
    }
  }

  if (!editing) {
    return (
      <li>
        {item.key} {item.title}{" "}
        {readOnly ? null : (
          <Button
            aria-label={`Rename ${item.key}`}
            onClick={() => {
              setTitle(item.title);
              setEditing(true);
            }}
            size="sm"
            variant="ghost"
          >
            Rename
          </Button>
        )}
      </li>
    );
  }
  return (
    <li>
      <Form onSubmit={(event) => void submit(event)}>
        <Field>
          <FieldLabel>New title of {item.key}</FieldLabel>
          <Input
            name="item-new-title"
            onChange={(event) => setTitle(event.target.value)}
            type="text"
            value={title}
          />
        </Field>
        <Button loading={pending} type="submit">
          Save
        </Button>
        <Button
          onClick={() => {
            clear();
            setEditing(false);
          }}
          variant="ghost"
        >
          Cancel
        </Button>
        <ActionError failure={failure} title="The title was not changed" />
      </Form>
    </li>
  );
}

function itemsOf(projectId: string): Query_Deserialize {
  return {
    type: "items",
    filter: {
      type: "and",
      value: [
        { type: "predicate", value: { type: "project", projects: [projectId] } },
        { type: "predicate", value: { type: "kind", kinds: ["epic", "task", "subtask"] } },
      ],
    },
    sort: [{ key: { type: "rank" } }],
    page: { limit: ITEM_PAGE_LIMIT },
  };
}

function ItemsPane({ project, readOnly }: { project: Node_Serialize; readOnly: boolean }) {
  const load = useCallback(() => ask(itemsOf(project.id), "items"), [project.id]);
  const { state, reload } = useLoaded(load);
  useCoreChanged(reload);

  return (
    <section aria-labelledby="items-heading">
      <h2 id="items-heading">Items of {project.title}</h2>
      {state.status === "loading" ? <Loading label="Loading items" /> : null}
      {state.status === "error" ? (
        <ErrorState failure={state.failure} onRetry={reload} title="The items could not be loaded" />
      ) : null}
      {state.status === "ready" && state.data.rows.length === 0 ? (
        <Empty>
          <EmptyHeader>
            <EmptyTitle>No items yet</EmptyTitle>
            <EmptyDescription>Create the first task below.</EmptyDescription>
          </EmptyHeader>
        </Empty>
      ) : null}
      {state.status === "ready" && state.data.rows.length > 0 ? (
        <ul>
          {state.data.rows.map((row) => (
            <ItemRow item={row.node} key={row.node.id} onChanged={reload} readOnly={readOnly} />
          ))}
        </ul>
      ) : null}
      {state.status === "ready" && state.data.total > state.data.rows.length ? (
        <p>
          Showing the first {state.data.rows.length} of {state.data.total} items.
        </p>
      ) : null}
      {readOnly ? null : <CreateItemForm onCreated={reload} projectId={project.id} />}
    </section>
  );
}

function OpenWorkspace({ info }: { info: WorkspaceInfo_Serialize }) {
  const [selected, setSelected] = useState<Node_Serialize | null>(null);
  const readOnly = info.read_only;
  return (
    <>
      <header>
        <h1>{info.workspace.name}</h1>
        <p className="text-muted-foreground text-sm">Working as {info.person.display_name}</p>
      </header>
      {readOnly ? (
        <Alert variant="warning">
          <AlertTitle>This workspace is read-only</AlertTitle>
          <AlertDescription>
            It was written by a newer version of Keel. You can read it here; changes are refused.
          </AlertDescription>
        </Alert>
      ) : null}
      <ProjectsPane onSelect={setSelected} readOnly={readOnly} selectedId={selected?.id ?? null} />
      {selected ? <ItemsPane key={selected.id} project={selected} readOnly={readOnly} /> : null}
    </>
  );
}

/** The workspace the app opened: its projects and the items of the selected project. */
export function WorkspaceScreen() {
  // Starting that failed stays failed until it is asked to run again: every later load is a retry.
  const load = useCallback((again: boolean) => call(commands.workspaceInfo(again)), []);
  const { state, reload } = useLoaded(load);

  return (
    <main className="flex flex-col gap-4 p-6">
      <div className="flex items-center justify-between gap-2">
        <AppVersion />
        <ThemeSwitch />
      </div>
      {state.status === "loading" ? <Loading label="Opening your workspace" /> : null}
      {state.status === "error" ? (
        <ErrorState
          failure={state.failure}
          onRetry={reload}
          title="The workspace could not be opened"
        />
      ) : null}
      {state.status === "ready" ? <OpenWorkspace info={state.data} /> : null}
    </main>
  );
}
