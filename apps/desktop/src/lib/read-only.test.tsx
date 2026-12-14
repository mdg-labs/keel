// The toast is placed by the stylesheet; without it the viewport has no size.
import "@/styles/globals.css";
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it } from "vitest";
import { page } from "vitest/browser";
import { cleanup } from "vitest-browser-react";
import { ToastProvider } from "@/components/ui/toast";
import { useRenameWorkspace } from "@/features/workspaces/use-workspaces";
import { installMockCore, refuse, workspaceInfo as infoOf } from "@/test/mock-core";
import { renderWithCore } from "@/test/render-core";
import { workspaceInfo } from "./core";
import { useReadOnly } from "./read-only";
import { showOpenedWorkspace, useCoreCommand, useWorkspaceInfo, WORKSPACE_INFO_KEY } from "./use-core";

afterEach(async () => {
  await cleanup();
  clearMocks();
});

function Probe() {
  return <p>{useReadOnly() ? "read-only" : "writable"}</p>;
}

/** Runs the load of the workspace info as the shell does, next to the probe. */
function LoadedProbe() {
  useWorkspaceInfo();
  return <Probe />;
}

describe("useReadOnly", () => {
  it("is false while nothing is cached, and starts no fetch of its own", async () => {
    const shell = installMockCore({ readOnly: true });
    await renderWithCore(<Probe />);
    await expect.element(page.getByText("writable", { exact: true })).toBeInTheDocument();
    expect(shell.callsOf("workspace_info")).toEqual([]);
  });

  it("is true for a cached read-only workspace and false for a writable one", async () => {
    installMockCore();
    const { client } = await renderWithCore(<Probe />);
    client.setQueryData(WORKSPACE_INFO_KEY, infoOf(true));
    await expect.element(page.getByText("read-only", { exact: true })).toBeInTheDocument();
    client.setQueryData(WORKSPACE_INFO_KEY, infoOf(false));
    await expect.element(page.getByText("writable", { exact: true })).toBeInTheDocument();
  });

  it("follows showOpenedWorkspace in both directions", async () => {
    installMockCore();
    const { client } = await renderWithCore(<Probe />);
    await showOpenedWorkspace(client, infoOf(true));
    await expect.element(page.getByText("read-only", { exact: true })).toBeInTheDocument();
    await showOpenedWorkspace(client, infoOf(false));
    await expect.element(page.getByText("writable", { exact: true })).toBeInTheDocument();
  });

  it("follows a retry of the workspace info that finds another state", async () => {
    const shell = installMockCore();
    const { client } = await renderWithCore(<LoadedProbe />);
    await expect.element(page.getByText("writable", { exact: true })).toBeInTheDocument();
    expect(shell.callsOf("workspace_info")).toHaveLength(1);

    shell.state.workspaces[0].read_only = true;
    await client.refetchQueries({ queryKey: WORKSPACE_INFO_KEY });
    await expect.element(page.getByText("read-only", { exact: true })).toBeInTheDocument();
  });
});

const REFUSED_EARLY = "This workspace was written by a newer version of Keel and can only be read.";
const REFUSED_BY_CORE =
  "the document has schema version 9; this Keel supports up to 2 and opens it read-only";

/** Sends a command through `useCoreCommand` and one through `useRenameWorkspace`, under the toasts. */
function Senders() {
  const command = useCoreCommand();
  const rename = useRenameWorkspace();
  return (
    <ToastProvider>
      <button
        onClick={() => command.mutate({ type: "rename_project", id: "p1", name: "Changed" })}
        type="button"
      >
        command
      </button>
      <button onClick={() => rename.mutate("Changed")} type="button">
        rename
      </button>
    </ToastProvider>
  );
}

const toasts = () => page.getByText("This workspace is read-only", { exact: true });

describe("a refused command", () => {
  /** A read-only workspace the app has been told about, so that the early refusal applies. */
  async function readOnlyShell() {
    const shell = installMockCore({ readOnly: true });
    await workspaceInfo(false);
    await renderWithCore(<Senders />);
    return shell;
  }

  it("shows one toast with the message when a command of useCoreCommand is refused early", async () => {
    const shell = await readOnlyShell();
    await page.getByRole("button", { name: "command", exact: true }).click();
    await expect.element(toasts()).toBeInTheDocument();
    await expect.element(page.getByText(REFUSED_EARLY, { exact: true })).toBeInTheDocument();
    expect(shell.callsOf("core_execute")).toEqual([]);
  });

  it("shows one toast with the message when the rename of the workspace is refused early", async () => {
    const shell = await readOnlyShell();
    await page.getByRole("button", { name: "rename", exact: true }).click();
    await expect.element(toasts()).toBeInTheDocument();
    await expect.element(page.getByText(REFUSED_EARLY, { exact: true })).toBeInTheDocument();
    expect(shell.callsOf("core_execute")).toEqual([]);
  });

  it("keeps one toast when several commands are refused in a row", async () => {
    await readOnlyShell();
    for (const name of ["command", "rename", "command"]) {
      await page.getByRole("button", { name, exact: true }).click();
    }
    await expect.element(toasts()).toBeInTheDocument();
    expect(toasts().elements()).toHaveLength(1);
  });

  it("shows the core's message when the core refuses a command the app thought it could send", async () => {
    const shell = installMockCore();
    await workspaceInfo(false);
    shell.state.failNext.set(
      "core_execute:rename_project",
      refuse({ kind: "read_only", doc_version: 9, supported: 2, message: REFUSED_BY_CORE }),
    );
    shell.state.failNext.set(
      "core_execute:rename_workspace",
      refuse({ kind: "read_only", doc_version: 9, supported: 2, message: REFUSED_BY_CORE }),
    );
    await renderWithCore(<Senders />);
    await page.getByRole("button", { name: "command", exact: true }).click();
    await expect.element(page.getByText(REFUSED_BY_CORE, { exact: true })).toBeInTheDocument();
    expect(toasts().elements()).toHaveLength(1);
    await page.getByRole("button", { name: "rename", exact: true }).click();
    expect(shell.callsOf("core_execute:rename_workspace")).toHaveLength(1);
    expect(toasts().elements()).toHaveLength(1);
  });
});
