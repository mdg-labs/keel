import { Link } from "@tanstack/react-router";
import { PencilIcon, PlusIcon } from "lucide-react";
import { useState } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from "@/components/ui/empty";
import { Skeleton } from "@/components/ui/skeleton";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { ErrorState } from "@/features/shell/states";
import type { Workflow_Serialize } from "@/lib/bindings.gen";
import { CreateWorkflowDialog } from "./create-workflow-dialog";
import { RenameWorkflowDialog } from "./rename-workflow-dialog";
import { liveStatuses, useWorkflowData } from "./workflow-data";

/** The workflows of the workspace, each with the projects that follow it. */
export function WorkflowList() {
  const data = useWorkflowData();
  const [creating, setCreating] = useState(false);
  const [renaming, setRenaming] = useState<Workflow_Serialize | null>(null);

  let body;
  if (data.isPending) {
    body = (
      <div aria-label="Loading workflows" className="flex flex-col gap-2" role="status">
        <Skeleton className="h-10 w-full" />
        <Skeleton className="h-10 w-full" />
        <Skeleton className="h-10 w-full" />
      </div>
    );
  } else if (data.error) {
    body = (
      <ErrorState
        error={data.error}
        onRetry={data.refetch}
        title="The workflows could not be loaded"
      />
    );
  } else if (data.workflows.length === 0) {
    body = (
      <Empty>
        <EmptyHeader>
          <EmptyTitle>No workflows</EmptyTitle>
          <EmptyDescription>This workspace has no workflow yet.</EmptyDescription>
        </EmptyHeader>
      </Empty>
    );
  } else {
    body = (
      <Table>
        <TableHeader>
          <TableRow>
            <TableHead>Workflow</TableHead>
            <TableHead>Statuses</TableHead>
            <TableHead>Projects</TableHead>
            <TableHead className="w-12">
              <span className="sr-only">Actions</span>
            </TableHead>
          </TableRow>
        </TableHeader>
        <TableBody>
          {data.workflows.map((workflow) => {
            const projects = data.followers.get(workflow.id) ?? [];
            return (
              <TableRow key={workflow.id}>
                <TableCell>
                  <Link
                    className="font-medium underline-offset-4 hover:underline"
                    params={{ workflowId: workflow.id }}
                    to="/settings/workflows/$workflowId"
                  >
                    {workflow.name}
                  </Link>
                </TableCell>
                <TableCell className="text-muted-foreground">
                  {liveStatuses(workflow).length}
                </TableCell>
                <TableCell>
                  {projects.length === 0 ? (
                    <span className="text-muted-foreground">No project follows this workflow</span>
                  ) : (
                    <div className="flex flex-wrap gap-1">
                      {projects.map((project) => (
                        <Badge key={project.id} variant="outline">
                          {project.key} {project.title}
                        </Badge>
                      ))}
                    </div>
                  )}
                </TableCell>
                <TableCell>
                  <Button
                    aria-label={`Rename ${workflow.name}`}
                    onClick={() => setRenaming(workflow)}
                    size="icon-sm"
                    variant="ghost"
                  >
                    <PencilIcon />
                  </Button>
                </TableCell>
              </TableRow>
            );
          })}
        </TableBody>
      </Table>
    );
  }

  return (
    <section className="flex flex-col gap-4">
      <div className="flex items-center justify-between gap-3">
        <h1 className="font-heading font-semibold text-xl">Workflows</h1>
        <Button onClick={() => setCreating(true)} size="sm">
          <PlusIcon />
          New workflow
        </Button>
      </div>
      {body}
      <CreateWorkflowDialog onOpenChange={setCreating} open={creating} />
      {renaming ? (
        <RenameWorkflowDialog onClose={() => setRenaming(null)} workflow={renaming} />
      ) : null}
    </section>
  );
}
