import { type FormEvent, useState } from "react";
import { AppVersion } from "@/components/app-version";
import { ThemeSwitch } from "@/components/theme-switch";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from "@/components/ui/empty";
import { Field, FieldLabel } from "@/components/ui/field";
import { Form } from "@/components/ui/form";
import { Input } from "@/components/ui/input";
import { Spinner } from "@/components/ui/spinner";
import type {
  Node_Serialize,
  Query_Deserialize,
  WorkspaceInfo_Serialize,
} from "@/lib/bindings.gen";
import type { CoreError } from "@/lib/core";
import { useCoreCommand, useCoreQuery, useWorkspaceInfo } from "@/lib/use-core";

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
  error,
  onRetry,
}: {
  title: string;
  error: CoreError;
  onRetry?: () => void;
}) {
  return (
    <Alert variant="error">
      <AlertTitle>{title}</AlertTitle>
      <AlertDescription>
        <p>{error.message}</p>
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
function ActionError({ title, error }: { title: string; error: CoreError | null }) {
  return error ? <ErrorState error={error} title={title} /> : null;
}

function CreateProjectForm() {
  const [name, setName] = useState("");
  const [key, setKey] = useState("");
  const create = useCoreCommand();

  function submit(event: FormEvent) {
    event.preventDefault();
    create.mutate(
      { type: "create_project", name, key_prefix: key },
      {
        onSuccess: () => {
          setName("");
          setKey("");
        },
      },
    );
  }

  return (
    <Form onSubmit={submit}>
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
      <Button loading={create.isPending} type="submit">
        Create project
      </Button>
      <ActionError error={create.error} title="The project was not created" />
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
  const projects = useCoreQuery({ type: "list_projects" }, "projects");

  return (
    <section aria-labelledby="projects-heading">
      <h2 id="projects-heading">Projects</h2>
      {projects.isPending ? <Loading label="Loading projects" /> : null}
      {projects.isError ? (
        <ErrorState
          error={projects.error}
          onRetry={() => void projects.refetch()}
          title="The projects could not be loaded"
        />
      ) : null}
      {projects.isSuccess && projects.data.length === 0 ? (
        <Empty>
          <EmptyHeader>
            <EmptyTitle>No projects yet</EmptyTitle>
            <EmptyDescription>Create the first project below.</EmptyDescription>
          </EmptyHeader>
        </Empty>
      ) : null}
      {projects.isSuccess && projects.data.length > 0 ? (
        <ul>
          {projects.data.map((project) => (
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
      {readOnly ? null : <CreateProjectForm />}
    </section>
  );
}

function CreateItemForm({ projectId }: { projectId: string }) {
  const [title, setTitle] = useState("");
  const create = useCoreCommand();

  function submit(event: FormEvent) {
    event.preventDefault();
    create.mutate(
      { type: "create_item", kind: "task", parent: projectId, title },
      { onSuccess: () => setTitle("") },
    );
  }

  return (
    <Form onSubmit={submit}>
      <Field>
        <FieldLabel>Task title</FieldLabel>
        <Input
          name="item-title"
          onChange={(event) => setTitle(event.target.value)}
          type="text"
          value={title}
        />
      </Field>
      <Button loading={create.isPending} type="submit">
        Create task
      </Button>
      <ActionError error={create.error} title="The task was not created" />
    </Form>
  );
}

function ItemRow({ item, readOnly }: { item: Node_Serialize; readOnly: boolean }) {
  const [editing, setEditing] = useState(false);
  const [title, setTitle] = useState(item.title);
  const update = useCoreCommand();

  function submit(event: FormEvent) {
    event.preventDefault();
    update.mutate(
      { type: "update_item", id: item.id, title },
      { onSuccess: () => setEditing(false) },
    );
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
      <Form onSubmit={submit}>
        <Field>
          <FieldLabel>New title of {item.key}</FieldLabel>
          <Input
            name="item-new-title"
            onChange={(event) => setTitle(event.target.value)}
            type="text"
            value={title}
          />
        </Field>
        <Button loading={update.isPending} type="submit">
          Save
        </Button>
        <Button
          onClick={() => {
            update.reset();
            setEditing(false);
          }}
          variant="ghost"
        >
          Cancel
        </Button>
        <ActionError error={update.error} title="The title was not changed" />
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
  const items = useCoreQuery(itemsOf(project.id), "items");

  return (
    <section aria-labelledby="items-heading">
      <h2 id="items-heading">Items of {project.title}</h2>
      {items.isPending ? <Loading label="Loading items" /> : null}
      {items.isError ? (
        <ErrorState
          error={items.error}
          onRetry={() => void items.refetch()}
          title="The items could not be loaded"
        />
      ) : null}
      {items.isSuccess && items.data.rows.length === 0 ? (
        <Empty>
          <EmptyHeader>
            <EmptyTitle>No items yet</EmptyTitle>
            <EmptyDescription>Create the first task below.</EmptyDescription>
          </EmptyHeader>
        </Empty>
      ) : null}
      {items.isSuccess && items.data.rows.length > 0 ? (
        <ul>
          {items.data.rows.map((row) => (
            <ItemRow item={row.node} key={row.node.id} readOnly={readOnly} />
          ))}
        </ul>
      ) : null}
      {items.isSuccess && items.data.total > items.data.rows.length ? (
        <p>
          Showing the first {items.data.rows.length} of {items.data.total} items.
        </p>
      ) : null}
      {readOnly ? null : <CreateItemForm projectId={project.id} />}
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
  const workspace = useWorkspaceInfo();

  return (
    <main className="flex flex-col gap-4 p-6">
      <div className="flex items-center justify-between gap-2">
        <AppVersion />
        <ThemeSwitch />
      </div>
      {workspace.isPending ? <Loading label="Opening your workspace" /> : null}
      {workspace.isError ? (
        <ErrorState
          error={workspace.error}
          onRetry={() => void workspace.refetch()}
          title="The workspace could not be opened"
        />
      ) : null}
      {workspace.isSuccess ? <OpenWorkspace info={workspace.data} /> : null}
    </main>
  );
}
