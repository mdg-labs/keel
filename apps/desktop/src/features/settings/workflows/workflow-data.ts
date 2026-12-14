import { useMemo } from "react";
import type {
  Node_Serialize,
  StatusCategory,
  Status_Serialize,
  WorkflowId,
  Workflow_Serialize,
} from "@/lib/bindings.gen";
import { CoreError } from "@/lib/core";
import { useCoreQuery } from "@/lib/use-core";

/** The colours a status is given, as the core stores them (a CSS colour). */
export const STATUS_COLORS = [
  { value: "#6b7280", label: "Gray" },
  { value: "#3b82f6", label: "Blue" },
  { value: "#22c55e", label: "Green" },
  { value: "#eab308", label: "Yellow" },
  { value: "#f97316", label: "Orange" },
  { value: "#ef4444", label: "Red" },
  { value: "#a855f7", label: "Purple" },
  { value: "#ec4899", label: "Pink" },
] as const;

export const STATUS_CATEGORIES: readonly { value: StatusCategory; label: string }[] = [
  { value: "todo", label: "To do" },
  { value: "in_progress", label: "In progress" },
  { value: "done", label: "Done" },
];

/** The text to show for a command that did not run: the core's own message when it refused. */
export function refusalOf(failure: unknown): string {
  return failure instanceof CoreError ? failure.message : String(failure);
}

/** The statuses of a workflow that are not deleted, in display order. */
export function liveStatuses(workflow: Workflow_Serialize): Status_Serialize[] {
  return workflow.statuses
    .filter((status) => !status.tombstone)
    .sort((a, b) => (a.rank < b.rank ? -1 : a.rank > b.rank ? 1 : 0));
}

/** The one line that says which projects follow a workflow. */
export function usedByLine(projects: readonly Node_Serialize[]): string {
  if (projects.length === 0) return "No project follows this workflow";
  return `Used by ${projects.map((project) => `${project.key} ${project.title}`).join(", ")}`;
}

/** The live workflows, and for each the projects that follow it. */
export function useWorkflowData(): {
  isPending: boolean;
  error: CoreError | null;
  refetch: () => void;
  workflows: Workflow_Serialize[];
  followers: ReadonlyMap<WorkflowId, Node_Serialize[]>;
} {
  const workflows = useCoreQuery({ type: "list_workflows" }, "workflows");
  const projects = useCoreQuery({ type: "list_projects" }, "projects");

  const followers = useMemo(() => {
    const byWorkflow = new Map<WorkflowId, Node_Serialize[]>();
    for (const project of projects.data ?? []) {
      if (!project.workflow) continue;
      byWorkflow.set(project.workflow, [...(byWorkflow.get(project.workflow) ?? []), project]);
    }
    return byWorkflow;
  }, [projects.data]);

  return {
    isPending: workflows.isPending || projects.isPending,
    error: workflows.error ?? projects.error,
    refetch: () => {
      if (workflows.isError) void workflows.refetch();
      if (projects.isError) void projects.refetch();
    },
    workflows: useMemo(
      () => (workflows.data ?? []).filter((workflow) => !workflow.tombstone),
      [workflows.data],
    ),
    followers,
  };
}
