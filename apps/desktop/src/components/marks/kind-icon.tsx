import { Layers, ListTree, SquareCheck } from "lucide-react";
import type { NodeKind } from "@/lib/bindings.gen";
import { cn } from "@/lib/utils";

export type ItemKind = Exclude<NodeKind, "project">;

const KINDS = {
  epic: { Icon: Layers, label: "Epic" },
  task: { Icon: SquareCheck, label: "Task" },
  subtask: { Icon: ListTree, label: "Subtask" },
} as const;

/** The kind of an item as one muted 14 px icon; its name is the accessible name. */
export function KindIcon({ kind, className }: { kind: ItemKind; className?: string }) {
  const { Icon, label } = KINDS[kind];
  return (
    <Icon
      aria-label={label}
      className={cn("size-3.5 shrink-0 text-muted-foreground", className)}
      data-kind={kind}
      data-slot="kind-icon"
      role="img"
    />
  );
}
