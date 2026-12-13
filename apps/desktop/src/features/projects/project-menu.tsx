import { PencilIcon, Trash2Icon } from "lucide-react";
import { type ReactNode, useState } from "react";
import {
  ContextMenu,
  ContextMenuItem,
  ContextMenuPopup,
  ContextMenuTrigger,
} from "@/components/ui/context-menu";
import { SidebarMenuItem } from "@/components/ui/sidebar";
import type { Node_Serialize } from "@/lib/bindings.gen";
import { DeleteProjectDialog } from "./delete-project-dialog";
import { RenameProjectDialog } from "./rename-project-dialog";

/**
 * A project's entry in the sidebar (`children` is what the entry shows) with its context menu:
 * "Rename" and "Delete". Each opens a dialog; `onDeleted` runs once the project is deleted.
 */
export function ProjectMenu({
  project,
  onDeleted,
  children,
}: {
  project: Node_Serialize;
  onDeleted: () => void;
  children: ReactNode;
}) {
  const [dialog, setDialog] = useState<"rename" | "delete" | null>(null);
  return (
    <>
      <ContextMenu>
        <ContextMenuTrigger render={<SidebarMenuItem />}>{children}</ContextMenuTrigger>
        <ContextMenuPopup align="start">
          <ContextMenuItem onClick={() => setDialog("rename")}>
            <PencilIcon />
            Rename…
          </ContextMenuItem>
          <ContextMenuItem onClick={() => setDialog("delete")} variant="destructive">
            <Trash2Icon />
            Delete…
          </ContextMenuItem>
        </ContextMenuPopup>
      </ContextMenu>
      {dialog === "rename" ? (
        <RenameProjectDialog onClose={() => setDialog(null)} project={project} />
      ) : null}
      {dialog === "delete" ? (
        <DeleteProjectDialog
          onClose={() => setDialog(null)}
          onDeleted={onDeleted}
          project={project}
        />
      ) : null}
    </>
  );
}
