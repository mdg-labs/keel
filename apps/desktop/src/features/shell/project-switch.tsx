import { Link } from "@tanstack/react-router";
import { ChevronDownIcon, FolderIcon, RefreshCwIcon } from "lucide-react";
import { ItemKey } from "@/components/marks";
import { Button } from "@/components/ui/button";
import { Menu, MenuItem, MenuLinkItem, MenuPopup, MenuTrigger } from "@/components/ui/menu";
import type { Node_Serialize } from "@/lib/bindings.gen";
import { useCoreQuery } from "@/lib/use-core";
import type { ProjectView } from "./device-state";

/**
 * The project's name in the header bar, as the button of a menu of the other live projects.
 * Choosing one opens it in the view that is open now, without the filter and the sort of this
 * project: they name statuses and people of its own workflow. While the list has never loaded the
 * menu says so, and when it failed it says that and offers to ask again; a list that loaded stays
 * as it is when a later refresh fails.
 */
export function ProjectSwitch({ project, view }: { project: Node_Serialize; view: ProjectView }) {
  const projects = useCoreQuery({ type: "list_projects" }, "projects");
  const others = projects.data?.filter((candidate) => candidate.id !== project.id);
  return (
    <Menu>
      <MenuTrigger
        render={
          <Button
            className="max-w-full min-w-0 font-semibold text-title sm:text-title"
            size="sm"
            variant="ghost"
          />
        }
      >
        <span className="truncate">{project.title}</span>
        <ChevronDownIcon aria-hidden className="size-3.5 text-muted-foreground" />
      </MenuTrigger>
      <MenuPopup align="start">
        {others === undefined ? (
          projects.isError && !projects.isFetching ? (
            <>
              <MenuItem disabled>Could not load projects</MenuItem>
              <MenuItem closeOnClick={false} onClick={() => void projects.refetch()}>
                <RefreshCwIcon />
                Try again
              </MenuItem>
            </>
          ) : (
            <MenuItem disabled>Loading projects</MenuItem>
          )
        ) : others.length === 0 ? (
          <MenuItem disabled>No other projects</MenuItem>
        ) : (
          others.map((other) => (
            <MenuLinkItem
              key={other.id}
              render={
                view === "board" ? (
                  <Link params={{ projectId: other.id }} to="/projects/$projectId/board" />
                ) : view === "calendar" ? (
                  <Link params={{ projectId: other.id }} to="/projects/$projectId/calendar" />
                ) : view === "gantt" ? (
                  <Link params={{ projectId: other.id }} to="/projects/$projectId/gantt" />
                ) : (
                  <Link params={{ projectId: other.id }} to="/projects/$projectId/list" />
                )
              }
            >
              <FolderIcon />
              <ItemKey>{other.key}</ItemKey>
              <span className="truncate">{other.title}</span>
            </MenuLinkItem>
          ))
        )}
      </MenuPopup>
    </Menu>
  );
}
