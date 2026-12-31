import {
  keepPreviousData,
  type QueryClient,
  useIsMutating,
  useMutation,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import { open, save } from "@tauri-apps/plugin-dialog";
import { toastManager } from "@/components/ui/toast";
import { announceDestructive } from "@/features/undo/announce";
import { undoSession } from "@/features/undo/instance";
import { folderName } from "@/features/workspaces/use-workspaces";
import {
  type AttachmentRef,
  commands,
  type NodeId,
  type Sha256Hex,
  type WorkspaceId,
  type WorkspaceInfo_Serialize,
} from "@/lib/bindings.gen";
import {
  announceOutcomeUnknown,
  CoreError,
  isOutcomeUnknown,
  settle,
  settleWrite,
  workspaceSwitches,
} from "@/lib/core";
import { useCoreCommand, WORKSPACE_INFO_KEY } from "@/lib/use-core";

const ADD_KEY = "attachment-add";
const MISSING_KEY = "attachments-missing";

/** The workspace a file command is for, read when the action starts: a dialog can outlast it. */
export function openWorkspaceId(client: QueryClient): WorkspaceId | undefined {
  return client.getQueryData<WorkspaceInfo_Serialize>(WORKSPACE_INFO_KEY)?.workspace.id;
}

/** Says why a file command failed, unless it was for a workspace that has since been left. */
function announceFailure(title: string, error: unknown, switches: number) {
  if (switches !== workspaceSwitches()) return;
  if (error instanceof CoreError && error.workspaceLeft) return;
  const description = error instanceof Error ? error.message : String(error);
  toastManager.add({ type: "error", title, description });
}

async function chooseFiles(switches: number): Promise<readonly string[]> {
  try {
    return (await open({ title: "Attach files", multiple: true, directory: false })) ?? [];
  } catch (error) {
    announceFailure("The file dialog could not be opened", error, switches);
    return [];
  }
}

/** Attaches the files one command each, so that each is undone and refused on its own. */
async function attach(
  client: QueryClient,
  workspace: WorkspaceId,
  node: NodeId,
  paths: readonly string[],
  switches: number,
) {
  for (const path of paths) {
    if (switches !== workspaceSwitches()) return;
    try {
      const executed = await settleWrite(commands.attachmentAdd(workspace, node, path));
      if (switches !== workspaceSwitches()) return;
      if (executed.change === null) {
        // The add stores the content again if it was missing, with no change of the document.
        void client.invalidateQueries({ queryKey: [MISSING_KEY] });
        toastManager.add({
          title: "File is in the workspace",
          description: `${folderName(path)} has the same content as an attachment of this item`,
        });
      } else {
        undoSession.record(executed);
      }
    } catch (error) {
      if (!isOutcomeUnknown(error)) {
        announceFailure(`Could not attach ${folderName(path)}`, error, switches);
      } else if (switches === workspaceSwitches()) {
        announceOutcomeUnknown(error, `It is not known whether ${folderName(path)} was attached`);
      }
    }
  }
}

/**
 * Attaches files to `node`: the paths given, or with `"dialog"` the ones chosen in the system's
 * file dialog. `pending` holds while files of `node` are being chosen or attached, from wherever
 * they came.
 */
export function useAddAttachments(node: NodeId) {
  const client = useQueryClient();
  const mutationKey = [ADD_KEY, node];
  const { mutate } = useMutation({
    mutationKey,
    mutationFn: async (source: readonly string[] | "dialog") => {
      const workspace = openWorkspaceId(client);
      if (workspace === undefined) return;
      const switches = workspaceSwitches();
      const paths = source === "dialog" ? await chooseFiles(switches) : source;
      await attach(client, workspace, node, paths, switches);
    },
  });
  return { add: mutate, pending: useIsMutating({ mutationKey }) > 0 };
}

/** Which of the stored contents the workspace no longer holds (`attachment_missing`). */
export function useMissingAttachments(hashes: Sha256Hex[]) {
  const workspace = openWorkspaceId(useQueryClient());
  return useQuery<Sha256Hex[], CoreError>({
    queryKey: [MISSING_KEY, workspace, hashes],
    queryFn: () => settle(commands.attachmentMissing(workspace as WorkspaceId, hashes)),
    enabled: workspace !== undefined && hashes.length > 0,
    // A file can go missing without any change of the document, so each opening asks again.
    staleTime: 0,
    // The rows stay while the list with one file more or less is checked.
    placeholderData: keepPreviousData,
  });
}

/** Opening and saving the files of `node`. A failure is a toast, and the files are checked again. */
export function useAttachmentFiles(node: NodeId) {
  const client = useQueryClient();

  async function run(title: string, action: (workspace: WorkspaceId, switches: number) => Promise<void>) {
    const workspace = openWorkspaceId(client);
    if (workspace === undefined) return;
    const switches = workspaceSwitches();
    try {
      await action(workspace, switches);
    } catch (error) {
      announceFailure(title, error, switches);
      void client.invalidateQueries({ queryKey: [MISSING_KEY] });
    }
  }

  return {
    open: (attachment: AttachmentRef) =>
      run(`Could not open ${attachment.file_name}`, async (workspace) => {
        await settle(commands.attachmentOpen(workspace, node, attachment.sha256));
      }),
    save: (attachment: AttachmentRef) =>
      run(`Could not save ${attachment.file_name}`, async (workspace, switches) => {
        const path = await save({ title: "Save attachment as", defaultPath: attachment.file_name });
        if (path === null || switches !== workspaceSwitches()) return;
        await settle(commands.attachmentSave(workspace, node, attachment.sha256, path));
        toastManager.add({ type: "success", title: "Attachment saved", description: folderName(path) });
      }),
  };
}

/**
 * Removes a file from `node` through `RemoveAttachment`, announced with an Undo when the core
 * left an inverse. Resolves `false` when the command did not run to its end.
 */
export function useRemoveAttachment(node: NodeId) {
  const command = useCoreCommand();

  async function remove(attachment: AttachmentRef): Promise<boolean> {
    const switches = workspaceSwitches();
    try {
      const executed = await command.mutateAsync({
        type: "remove_attachment",
        node,
        sha256: attachment.sha256,
      });
      if (switches === workspaceSwitches()) {
        announceDestructive(executed, { title: "Attachment removed", description: attachment.file_name });
      }
      return true;
    } catch (failure) {
      // A read-only refusal and an unknown outcome have their own toast (`execute`).
      if (!(failure instanceof CoreError && (failure.readOnly || failure.outcomeUnknown))) {
        announceFailure(`Could not remove ${attachment.file_name}`, failure, switches);
      }
      return false;
    }
  }

  return { remove, pending: command.isPending };
}
