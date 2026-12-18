import { Link } from "@tanstack/react-router";
import type { ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { type HistoryNames, NAME_PLACEHOLDER } from "@/features/history/use-history-names";
import type { HistoryEntity, HistoryEntry_Serialize, NodeId } from "@/lib/bindings.gen";
import { useCoreQuery } from "@/lib/use-core";

const MUTED = "text-muted-foreground";

/** A name that cannot be told: the read failed, or no such entity is there. */
function Unknown({ what }: { what: string }) {
  return <span className={MUTED}>unknown {what}</span>;
}

/** A project, by its title; its deletion is marked. Nothing links to a project from here. */
function ProjectSubject({ id }: { id: NodeId }) {
  const project = useCoreQuery({ type: "get_project", id }, "project");
  if (project.isPending) return <span className={MUTED}>{NAME_PLACEHOLDER}</span>;
  if (!project.data) return <Unknown what="item" />;
  return (
    <span>
      {project.data.title}
      {project.data.tombstone ? <span className={MUTED}> (deleted)</span> : null}
    </span>
  );
}

/**
 * A node that is not shown as an item: a deleted or hidden item, by its key and title with the
 * reason, or else a project. It is text, never a link, as the detail panel does not open it.
 */
function UnshownSubject({ id }: { id: NodeId }) {
  const item = useCoreQuery({ type: "get_item", id, include_deleted: true }, "item");
  if (item.isPending) return <span className={MUTED}>{NAME_PLACEHOLDER}</span>;
  if (item.isError) return <Unknown what="item" />;
  if (!item.data) return <ProjectSubject id={id} />;
  const { node } = item.data;
  return (
    <span>
      {node.key} {node.title}
      <span className={MUTED}> ({node.tombstone ? "deleted" : "hidden"})</span>
    </span>
  );
}

/** A node as a link that opens its detail panel when it is a live item the panel can show. */
function NodeSubject({ id }: { id: NodeId }) {
  const item = useCoreQuery({ type: "get_item", id }, "item");
  if (item.isPending) return <span className={MUTED}>{NAME_PLACEHOLDER}</span>;
  if (item.isError) return <Unknown what="item" />;
  if (!item.data) return <UnshownSubject id={id} />;
  const { node } = item.data;
  return (
    <Button
      className="h-auto p-0 align-baseline text-xs"
      render={<Link search={(previous) => ({ ...previous, item: id })} to="/activity" />}
      size="xs"
      variant="link"
    >
      {node.key} {node.title}
    </Button>
  );
}

/** The two items of each dependency the loaded entries tell of, by the dependency's ID. */
export type DependencyEnds = ReadonlyMap<string, { from: NodeId; to: NodeId }>;

/**
 * The ends of the dependencies the entries name. The entry that added a dependency lists them (its
 * `from` and `to`), and the entry that removed it lists only that it was removed, so the ends come
 * from whichever entry of the loaded feed holds them: a dependency whose adding is not loaded has
 * none.
 */
export function dependencyEnds(entries: readonly HistoryEntry_Serialize[]): DependencyEnds {
  const found = new Map<string, { from?: NodeId; to?: NodeId }>();
  for (const entry of entries) {
    if (entry.entity.type !== "dependency") continue;
    const ends = found.get(entry.entity.id) ?? {};
    for (const change of entry.changes) {
      if ((change.field === "from" || change.field === "to") && typeof change.new === "string") {
        ends[change.field] = change.new;
      }
    }
    found.set(entry.entity.id, ends);
  }
  const both = new Map<string, { from: NodeId; to: NodeId }>();
  for (const [id, { from, to }] of found) {
    if (from !== undefined && to !== undefined) both.set(id, { from, to });
  }
  return both;
}

/** An item of a dependency by its key, whether the item is live, deleted or hidden. */
function ItemKey({ id }: { id: NodeId }) {
  const item = useCoreQuery({ type: "get_item", id, include_deleted: true }, "item");
  if (item.isPending) return <span className={MUTED}>{NAME_PLACEHOLDER}</span>;
  if (item.isError || !item.data) return <Unknown what="item" />;
  return <>{item.data.node.key}</>;
}

/** A dependency by the keys of its two items, predecessor first; one whose ends are not known is
 * named neutrally. */
function DependencySubject({ id, ends }: { id: string; ends: DependencyEnds }) {
  const found = ends.get(id);
  if (!found) return <span className={MUTED}>a dependency</span>;
  return (
    <span>
      dependency <ItemKey id={found.from} /> → <ItemKey id={found.to} />
    </span>
  );
}

/**
 * What an entry of the feed is about. An item is a link to its detail panel; a deleted or hidden
 * item, a project and the other entities are text; a dependency is named by the keys of its two
 * items. An entry the history could not place under an entity says so, in a neutral form.
 */
export function EntitySubject({
  entity,
  names,
  ends,
}: {
  entity: HistoryEntity;
  names: HistoryNames;
  ends: DependencyEnds;
}): ReactNode {
  switch (entity.type) {
    case "node":
      return <NodeSubject id={entity.id} />;
    case "workspace":
      return "the workspace";
    case "person":
      return `person ${names.person(entity.id)}`;
    case "workflow":
      return `workflow ${names.workflow(entity.id)}`;
    case "field": {
      const lookup = names.field(entity.id);
      if (lookup.state === "pending") return NAME_PLACEHOLDER;
      if (lookup.state === "unknown") return "unknown field";
      return `field ${lookup.field.name}${lookup.field.tombstone ? " (deleted)" : ""}`;
    }
    case "view":
      return "a saved view";
    case "dependency":
      return <DependencySubject ends={ends} id={entity.id} />;
    case "unplaced":
      return <span className={MUTED}>other changes</span>;
  }
}
