import { useMemo } from "react";
import { useProjectDependencies } from "@/features/item-detail/dependencies/use-dependencies";
import type { NodeId } from "@/lib/bindings.gen";
import type { CoreError } from "@/lib/core";
import { type GanttLink, linksOf } from "./links";

const NO_LINKS: readonly GanttLink[] = [];

/** What the chart's links are drawn from. */
export type GanttLinks = {
  /** The links of the project's live dependencies; none while they have not been read, or when the read failed with nothing read before. */
  links: readonly GanttLink[];
  /** Whether the read has ended, in an answer or in an error: the first drawing waits for it. */
  settled: boolean;
  /** A read that failed: the links shown are those of the last read, if there was one. */
  failed: { error: CoreError; retry: () => void } | null;
};

/**
 * Reads the dependencies of the project (`ListDependencies`, the read the item panel's Dependencies
 * section shares, refetched when `core-changed` names a dependency, an item or the project), so
 * that a change from the panel or from another process reaches the chart without a remount. A read
 * that fails never takes the chart away: it draws without links, or with the last ones, and says
 * so.
 */
export function useGanttLinks(projectId: NodeId): GanttLinks {
  const read = useProjectDependencies(projectId);
  const rows = read.data?.dependencies;
  const links = useMemo(() => (rows ? linksOf(rows) : NO_LINKS), [rows]);
  return {
    links,
    settled: !read.isPending,
    failed: read.isError ? { error: read.error, retry: () => void read.refetch() } : null,
  };
}
