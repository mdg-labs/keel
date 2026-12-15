import { Link } from "@tanstack/react-router";
import { EllipsisIcon, KeyRoundIcon, PencilIcon, SettingsIcon, Trash2Icon } from "lucide-react";
import { type ComponentType, type ReactElement, type ReactNode, useState } from "react";
import {
  ContextMenu,
  ContextMenuItem,
  ContextMenuLinkItem,
  ContextMenuPopup,
  ContextMenuSeparator,
  ContextMenuTrigger,
} from "@/components/ui/context-menu";
import {
  Menu,
  MenuItem,
  MenuLinkItem,
  MenuPopup,
  MenuSeparator,
  MenuTrigger,
} from "@/components/ui/menu";
import { SidebarMenuAction, SidebarMenuItem } from "@/components/ui/sidebar";
import { Tooltip, TooltipPopup, TooltipTrigger } from "@/components/ui/tooltip";
import type { Node_Serialize } from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";
import { DeleteProjectDialog } from "./delete-project-dialog";
import { KeyPrefixDialog } from "./key-prefix-dialog";
import { RenameProjectDialog } from "./rename-project-dialog";

type ProjectDialog = "rename" | "key-prefix" | "delete";

/** What the context menu and the "…" menu share, so both offer the same entries. */
function ProjectMenuItems({
  Item,
  LinkItem,
  Separator,
  projectId,
  onChoose,
}: {
  Item: ComponentType<{
    children: ReactNode;
    disabled?: boolean;
    onClick: () => void;
    variant?: "default" | "destructive";
  }>;
  LinkItem: ComponentType<{ children: ReactNode; render: ReactElement }>;
  Separator: ComponentType;
  projectId: string;
  onChoose: (dialog: ProjectDialog) => void;
}) {
  const readOnly = useReadOnly();
  return (
    <>
      <LinkItem render={<Link params={{ projectId }} to="/projects/$projectId/settings" />}>
        <SettingsIcon />
        Project settings
      </LinkItem>
      <Item disabled={readOnly} onClick={() => onChoose("rename")}>
        <PencilIcon />
        Rename…
      </Item>
      <Item disabled={readOnly} onClick={() => onChoose("key-prefix")}>
        <KeyRoundIcon />
        Change key prefix…
      </Item>
      <Separator />
      <Item disabled={readOnly} onClick={() => onChoose("delete")} variant="destructive">
        <Trash2Icon />
        Delete…
      </Item>
    </>
  );
}

/**
 * A project's entry in the sidebar (`children` is what the entry shows) with its context menu and
 * a "…" menu that shows on hover and on keyboard focus, both offering "Project settings" (a link
 * to the settings page), "Rename", "Change key prefix" and "Delete" (each opens a dialog);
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
  const [dialog, setDialog] = useState<ProjectDialog | null>(null);
  return (
    <>
      <ContextMenu>
        <ContextMenuTrigger render={<SidebarMenuItem />}>
          {children}
          <Menu>
            <Tooltip>
              <TooltipTrigger
                render={
                  <MenuTrigger
                    render={
                      <SidebarMenuAction
                        aria-label={`Actions for ${project.title}`}
                        showOnHover
                      />
                    }
                  />
                }
              >
                <EllipsisIcon />
              </TooltipTrigger>
              <TooltipPopup side="right">Project actions</TooltipPopup>
            </Tooltip>
            <MenuPopup align="start">
              <ProjectMenuItems
                Item={MenuItem}
                LinkItem={MenuLinkItem}
                onChoose={setDialog}
                projectId={project.id}
                Separator={MenuSeparator}
              />
            </MenuPopup>
          </Menu>
        </ContextMenuTrigger>
        <ContextMenuPopup align="start">
          <ProjectMenuItems
            Item={ContextMenuItem}
            LinkItem={ContextMenuLinkItem}
            onChoose={setDialog}
            projectId={project.id}
            Separator={ContextMenuSeparator}
          />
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
