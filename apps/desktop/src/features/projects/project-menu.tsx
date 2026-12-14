import { Link } from "@tanstack/react-router";
import { KeyRoundIcon, PencilIcon, SettingsIcon, Trash2Icon } from "lucide-react";
import { type ReactNode, useState } from "react";
import {
  ContextMenu,
  ContextMenuItem,
  ContextMenuLinkItem,
  ContextMenuPopup,
  ContextMenuTrigger,
} from "@/components/ui/context-menu";
import { SidebarMenuItem } from "@/components/ui/sidebar";
import type { Node_Serialize } from "@/lib/bindings.gen";
import { DeleteProjectDialog } from "./delete-project-dialog";
import { KeyPrefixDialog } from "./key-prefix-dialog";
import { RenameProjectDialog } from "./rename-project-dialog";

/**
 * A project's entry in the sidebar (`children` is what the entry shows) with its context menu:
 * "Project settings" (a link to the settings page), "Rename", "Change key prefix" and "Delete" (each
 * opens a dialog);
 * `onDeleted` runs once the project is deleted.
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
  const [dialog, setDialog] = useState<"rename" | "key-prefix" | "delete" | null>(null);
  return (
    <>
      <ContextMenu>
        <ContextMenuTrigger render={<SidebarMenuItem />}>{children}</ContextMenuTrigger>
        <ContextMenuPopup align="start">
          <ContextMenuLinkItem
            render={<Link params={{ projectId: project.id }} to="/projects/$projectId/settings" />}
          >
            <SettingsIcon />
            Project settings
          </ContextMenuLinkItem>
          <ContextMenuItem onClick={() => setDialog("rename")}>
            <PencilIcon />
            Rename…
          </ContextMenuItem>
          <ContextMenuItem onClick={() => setDialog("key-prefix")}>
            <KeyRoundIcon />
            Change key prefix…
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
      {dialog === "key-prefix" ? (
        <KeyPrefixDialog onClose={() => setDialog(null)} project={project} />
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
