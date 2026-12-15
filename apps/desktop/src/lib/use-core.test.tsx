import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { installMockCore, node, refuse } from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
import { openWorkspace, workspaceInfo } from "./core";
import { useCoreCommand, useCoreQuery } from "./use-core";

afterEach(async () => {
  await cleanup();
  clearMocks();
});

/** Lists the projects and creates one: the smallest screen that reads and writes through the hooks. */
function Projects() {
  const projects = useCoreQuery({ type: "list_projects" }, "projects");
  const create = useCoreCommand();
  return (
    <section>
      {projects.isPending ? <p>loading</p> : null}
      {projects.isError ? <p role="alert">{projects.error.message}</p> : null}
      {projects.isSuccess ? (
        <ul>
          {projects.data.map((project) => (
            <li key={project.id}>{project.title}</li>
          ))}
        </ul>
      ) : null}
      <button
        onClick={() => create.mutate({ type: "create_project", name: "Website", key_prefix: "WEB" })}
        type="button"
      >
        create
      </button>
      {create.isError ? <p role="alert">{`${create.error.kind}: ${create.error.message}`}</p> : null}
    </section>
  );
}

/** Lets pending events and the refetches they start settle. */
function settle() {
  return new Promise((resolve) => setTimeout(resolve, 50));
}

describe("useCoreQuery and useCoreCommand", () => {
  it("refetches a mounted query when a command is followed by core-changed", async () => {
    const core = installMockCore();
    await renderWithCore(<Projects />);
    await expect.element(page.getByRole("list")).toBeInTheDocument();
    expect(core.callsOf("core_query:list_projects")).toHaveLength(1);

    await page.getByRole("button", { name: "create", exact: true }).click();

    await expect.element(page.getByText("Website")).toBeInTheDocument();
    expect(core.callsOf("core_execute:create_project")).toHaveLength(1);
    expect(core.callsOf("core_query:list_projects")).toHaveLength(2);
  });

  it("refetches a mounted query on an event for a change from elsewhere", async () => {
    const core = installMockCore();
    await renderWithCore(<Projects />);
    await expect.element(page.getByRole("list")).toBeInTheDocument();

    core.state.projects.push(node("p9", "project", "ELSE", "From elsewhere"));
    await core.emitChange([{ type: "project", id: "p9" }]);
    await expect.element(page.getByText("From elsewhere")).toBeInTheDocument();
    expect(core.callsOf("core_query:list_projects")).toHaveLength(2);
  });

  it("does not refetch a mounted query for an event of an entity kind it does not read", async () => {
    const core = installMockCore();
    await renderWithCore(<Projects />);
    await expect.element(page.getByRole("list")).toBeInTheDocument();

    await core.emitChange([{ type: "view", id: "v1" }]);
    await settle();
    expect(core.callsOf("core_query:list_projects")).toHaveLength(1);

    // The same query does refetch for a kind it reads, so the wait above was long enough to see.
    await core.emitChange([{ type: "project", id: "p1" }]);
    await expect.poll(() => core.callsOf("core_query:list_projects")).toHaveLength(2);
  });

  it("refetches every mounted query for an event that names no entity", async () => {
    const core = installMockCore();
    await renderWithCore(<Projects />);
    await expect.element(page.getByRole("list")).toBeInTheDocument();

    await core.emitChange();
    await expect.poll(() => core.callsOf("core_query:list_projects")).toHaveLength(2);
  });

  it("stops listening when the tree unmounts", async () => {
    const core = installMockCore();
    const view = await renderWithCore(<Projects />);
    await expect.element(page.getByRole("list")).toBeInTheDocument();
    await view.unmount();

    await core.emitChange([{ type: "project", id: "p1" }]);
    await settle();
    expect(core.callsOf("core_query:list_projects")).toHaveLength(1);
  });

  it("gives a failed read as an error, never as an empty answer", async () => {
    const core = installMockCore();
    core.state.failNext.set(
      "core_query:list_projects",
      refuse({ kind: "storage", message: "storage: disk" }),
    );
    await renderWithCore(<Projects />);
    const alert = page.getByRole("alert");
    await expect.element(alert).toBeInTheDocument();
    expect(alert.element().textContent).toBe("storage: disk");
    await expect.element(page.getByRole("list")).not.toBeInTheDocument();
  });

  it("drops the refusal of a read sent for a workspace the app has left and shows the open workspace's data", async () => {
    const core = installMockCore();
    core.state.workspaces.push({
      id: "w2",
      dir: "C:\\data\\workspaces\\w2",
      name: "Second",
      read_only: false,
      problem: null,
    });
    core.state.projects.push(node("p1", "project", "ONE", "In the first workspace"));
    await workspaceInfo(false);
    let release = () => {};
    core.state.queued.set(
      "core_query:list_projects",
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    );
    await renderWithCore(<Projects />);
    await expect.poll(() => core.callsOf("core_query:list_projects")).toHaveLength(1);

    // The shell switches while the read is on its way, and the read is answered afterwards.
    await openWorkspace("w2");
    core.state.projects.splice(0, core.state.projects.length, node("p2", "project", "TWO", "In the second workspace"));
    release();

    await expect.element(page.getByText("In the second workspace")).toBeInTheDocument();
    await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
    expect(core.callsOf("core_query:list_projects").map((call) => call.workspace)).toEqual(["w1", "w2"]);
  });

  it("gives a refused command as a keel error and writes nothing", async () => {
    const core = installMockCore();
    await renderWithCore(<Projects />);
    await expect.element(page.getByRole("list")).toBeInTheDocument();
    core.state.failNext.set(
      "core_execute:create_project",
      refuse({ kind: "validation", message: "invalid: the key prefix is used" }),
    );

    await page.getByRole("button", { name: "create", exact: true }).click();
    const alert = page.getByRole("alert");
    await expect.element(alert).toBeInTheDocument();
    expect(alert.element().textContent).toBe("keel: invalid: the key prefix is used");
    await settle();
    expect(core.callsOf("core_query:list_projects")).toHaveLength(1);
  });

  it("gives a failure of the framework as a framework error", async () => {
    const core = installMockCore();
    await renderWithCore(<Projects />);
    await expect.element(page.getByRole("list")).toBeInTheDocument();
    core.state.failNext.set("core_execute:create_project", () => {
      throw "command core_execute not found";
    });

    await page.getByRole("button", { name: "create", exact: true }).click();
    const alert = page.getByRole("alert");
    await expect.element(alert).toBeInTheDocument();
    expect(alert.element().textContent).toBe(
      "framework: The app could not run the command: command core_execute not found",
    );
  });
});
