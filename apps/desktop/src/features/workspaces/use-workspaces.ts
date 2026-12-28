import {
  useMutation,
  type UseMutationResult,
  useQuery,
  useQueryClient,
  type UseQueryResult,
} from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import type {
  Executed_Serialize,
  WorkspaceId,
  WorkspaceSummary_Serialize,
} from "@/lib/bindings.gen";
import {
  CoreError,
  createWorkspace,
  currentWorkspace,
  execute,
  listWorkspaces,
  openWorkspace,
} from "@/lib/core";
import { forgetLastOpen, readLastOpen } from "@/features/shell/device-state";
import { showOpenedWorkspace, WORKSPACE_INFO_KEY, WORKSPACES_KEY } from "@/lib/use-core";

/** The workspace that is open and the other folders of the data folder, as the switcher lists them. */
export type Workspaces = {
  current: WorkspaceSummary_Serialize;
  others: WorkspaceSummary_Serialize[];
};

/** The last part of a folder path: how a workspace that cannot be read is told apart. */
export function folderName(dir: string): string {
  return dir.split(/[\\/]/).filter(Boolean).pop() ?? dir;
}

/**
 * The workspaces of the data folder, read each time `enabled` turns on (the switcher is open):
 * what is on disk can change between two looks. A failed read has `error`, never an empty list.
 */
export function useWorkspaces(enabled: boolean): UseQueryResult<Workspaces, CoreError> {
  return useQuery<Workspaces, CoreError>({
    queryKey: WORKSPACES_KEY,
    enabled,
    staleTime: 0,
    queryFn: async () => {
      const [listed, current] = await Promise.all([listWorkspaces(), currentWorkspace()]);
      // A folder with no ID (one that cannot be read) is never the open workspace.
      const others = listed.filter(
        (workspace) => workspace.id == null || workspace.id !== current.id,
      );
      return { current, others };
    },
  });
}

/**
 * Every workspace of the data folder, for the window that shows the error of a start that failed:
 * no workspace is open then, so none is left out. Read each time the window shows it. A failed
 * read has `error`, never an empty list.
 */
export function useStartWorkspaces(): UseQueryResult<WorkspaceSummary_Serialize[], CoreError> {
  return useQuery<WorkspaceSummary_Serialize[], CoreError>({
    queryKey: [...WORKSPACES_KEY, "start"],
    staleTime: 0,
    queryFn: listWorkspaces,
  });
}

/**
 * What has to follow a switch: the app shows the opened workspace, from its start page. The
 * project that was open last belongs to the workspace that was left, so the start page does not
 * go back to it.
 */
export function useShowOpened() {
  const client = useQueryClient();
  const navigate = useNavigate();
  return async (info: Parameters<typeof showOpenedWorkspace>[1]) => {
    await showOpenedWorkspace(client, info);
    const last = readLastOpen();
    if (last) forgetLastOpen(last.projectId);
    await navigate({ to: "/" });
  };
}

/** Opens another workspace and shows it. A failure leaves the open workspace as it was. */
export function useOpenWorkspace(): UseMutationResult<void, CoreError, WorkspaceId> {
  const show = useShowOpened();
  return useMutation<void, CoreError, WorkspaceId>({
    mutationFn: async (id) => {
      await show(await openWorkspace(id));
    },
  });
}

/**
 * Creates a workspace and opens it. A workspace that was created and could not be opened is
 * reported as that, since it is there to open from the list.
 */
export function useCreateWorkspace(): UseMutationResult<void, CoreError, string> {
  const client = useQueryClient();
  const show = useShowOpened();
  return useMutation<void, CoreError, string>({
    mutationFn: async (name) => {
      const created = await createWorkspace(name);
      if (created.id == null) {
        throw CoreError.framework("The core created a workspace without an ID");
      }
      try {
        await show(await openWorkspace(created.id));
      } catch (failure) {
        void client.resetQueries({ queryKey: WORKSPACES_KEY });
        const why = failure instanceof Error ? failure.message : String(failure);
        throw CoreError.framework(
          `The workspace "${name}" was created but could not be opened: ${why}`,
          failure,
        );
      }
    },
  });
}

/** Renames the open workspace; the name in the window follows. */
export function useRenameWorkspace(): UseMutationResult<Executed_Serialize, CoreError, string> {
  const client = useQueryClient();
  return useMutation<Executed_Serialize, CoreError, string>({
    mutationFn: (name) => execute({ type: "rename_workspace", name }),
    onSuccess: async () => {
      void client.resetQueries({ queryKey: WORKSPACES_KEY });
      await client.invalidateQueries({ queryKey: WORKSPACE_INFO_KEY });
    },
  });
}
