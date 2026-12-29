import { useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import {
  BracesIcon,
  EllipsisIcon,
  ImportIcon,
  KeyRoundIcon,
  PencilIcon,
  SettingsIcon,
  TableIcon,
  Trash2Icon,
} from "lucide-react";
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
import { Spinner } from "@/components/ui/spinner";
import { Tooltip, TooltipPopup, TooltipTrigger } from "@/components/ui/tooltip";
import { startImport } from "@/features/import/import";
import { useReadOnlyReason } from "@/features/import/read-only-reason";
import type { Node_Serialize } from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";
import { DeleteProjectDialog } from "./delete-project-dialog";
import { exportToFile, useIsExporting } from "./export";
import { KeyPrefixDialog } from "./key-prefix-dialog";
import { RenameProjectDialog } from "./rename-project-dialog";

type ProjectDialog = "rename" | "key-prefix" | "delete";

/** What the context menu and the "…" menu share, so both offer the same entries. */
function ProjectMenuItems({
  Item,
  LinkItem,
  Separator,
  project,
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
  project: Node_Serialize;
  onChoose: (dialog: ProjectDialog) => void;
}) {
  const readOnly = useReadOnly();
  const readOnlyReason = useReadOnlyReason();
  const client = useQueryClient();
  const isExporting = useIsExporting();
  const exportingCsv = isExporting({ format: "csv", project });
  const exportingJson = isExporting({ format: "json", project });
  return (
    <>
      <LinkItem
        render={<Link params={{ projectId: project.id }} to="/projects/$projectId/settings" />}
      >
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
      <Item
        disabled={readOnlyReason !== null}
        onClick={() => void startImport(client, project)}
      >
        <ImportIcon />
        {readOnlyReason === null ? (
          "Import from CSV…"
        ) : (
          <span className="flex min-w-0 flex-col">
            <span>Import from CSV…</span>
            <span className="max-w-56 whitespace-normal text-muted-foreground text-xs">
              {readOnlyReason}
            </span>
          </span>
        )}
      </Item>
      <Item
        disabled={exportingCsv}
        onClick={() => void exportToFile(client, { format: "csv", project })}
      >
        {exportingCsv ? <Spinner /> : <TableIcon />}
        Export as CSV…
      </Item>
      <Item
        disabled={exportingJson}
        onClick={() => void exportToFile(client, { format: "json", project })}
      >
        {exportingJson ? <Spinner /> : <BracesIcon />}
        Export as JSON…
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
 * to the settings page), "Rename", "Change key prefix" and "Delete" (each opens a dialog), "Import
 * from CSV" (an open dialog; disabled with the reason in a read-only workspace) and the exports as
 * CSV and JSON (each opens a save dialog, and works in a read-only workspace); `onDeleted` runs
 * once the project is deleted.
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
                project={project}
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
            project={project}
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
