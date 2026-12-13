import { Link } from "@tanstack/react-router";
import { ArrowLeftIcon } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from "@/components/ui/empty";
import { Skeleton } from "@/components/ui/skeleton";
import { ErrorState } from "@/features/shell/states";
import type { NodeId } from "@/lib/bindings.gen";
import { useCoreQuery } from "@/lib/use-core";
import { ProjectFields } from "./project-fields";
import { ProjectWorkflow } from "./project-workflow";

/** The settings of one project, one section for each group of them. */
export function ProjectSettingsPage({ projectId }: { projectId: NodeId }) {
  const projects = useCoreQuery({ type: "list_projects" }, "projects");

  if (projects.isPending) {
    return (
      <div aria-label="Loading the project" className="flex flex-col gap-3" role="status">
        <Skeleton className="h-8 w-64" />
        <Skeleton className="h-10 w-full" />
      </div>
    );
  }
  if (projects.error) {
    return (
      <ErrorState
        error={projects.error}
        onRetry={() => void projects.refetch()}
        title="The project could not be loaded"
      />
    );
  }
  const project = projects.data.find((candidate) => candidate.id === projectId);
  if (!project) {
    return (
      <Empty>
        <EmptyHeader>
          <EmptyTitle>Project not found</EmptyTitle>
          <EmptyDescription>This workspace has no such project.</EmptyDescription>
        </EmptyHeader>
        <Button render={<Link to="/" />} variant="outline">
          Back to start
        </Button>
      </Empty>
    );
  }

  return (
    <section className="flex flex-col gap-6">
      <div className="flex flex-col gap-1">
        <div>
          <Button
            render={<Link params={{ projectId: project.id }} search={{}} to="/projects/$projectId/list" />}
            size="sm"
            variant="ghost"
          >
            <ArrowLeftIcon />
            {project.title}
          </Button>
        </div>
        <h1 className="font-heading font-semibold text-xl">{project.title} settings</h1>
      </div>
      <ProjectWorkflow project={project} />
      <ProjectFields project={project} />
    </section>
  );
}
