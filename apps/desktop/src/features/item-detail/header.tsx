import { CheckIcon, CopyIcon } from "lucide-react";
import { useState } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import type { NodeKind, Node_Serialize } from "@/lib/bindings.gen";

const KINDS: Record<NodeKind, string> = {
  project: "Project",
  epic: "Epic",
  task: "Task",
  subtask: "Subtask",
};

function CopyKey({ itemKey }: { itemKey: string }) {
  const [state, setState] = useState<"idle" | "copied" | "failed">("idle");
  return (
    <span className="flex items-center gap-1">
      <Button
        aria-label={`Copy key ${itemKey}`}
        onClick={() => {
          navigator.clipboard.writeText(itemKey).then(
            () => setState("copied"),
            () => setState("failed"),
          );
        }}
        size="xs"
        variant="ghost"
      >
        <span className="font-mono">{itemKey}</span>
        {state === "copied" ? <CheckIcon /> : <CopyIcon />}
      </Button>
      <span aria-live="polite" className="text-muted-foreground text-xs">
        {state === "copied" ? "Copied" : state === "failed" ? "Could not copy" : ""}
      </span>
    </span>
  );
}

/**
 * The key, the kind and the title of an item. The title is edited in place: what is being typed
 * stays when the item is refetched, and is sent when the field loses focus or Enter is pressed.
 */
export function ItemHeader({
  node,
  onRename,
  error,
}: {
  node: Node_Serialize;
  /** Sends the new title; false when the core refused it. */
  onRename: (title: string) => Promise<boolean>;
  error?: string;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  const [submitted, setSubmitted] = useState<{ title: string; updatedAt: number } | null>(null);

  // A sent title is shown until the refetch brings it (or any later change of the item).
  const pending =
    submitted && node.title !== submitted.title && node.audit.updated_at === submitted.updatedAt
      ? submitted.title
      : null;

  async function commit() {
    if (draft === null) return;
    const title = draft.trim();
    setDraft(null);
    if (title === node.title) return;
    setSubmitted({ title, updatedAt: node.audit.updated_at });
    if (!(await onRename(title))) {
      setSubmitted(null);
      setDraft(title);
    }
  }

  return (
    <div className="flex flex-col gap-2">
      <div className="flex items-center gap-2">
        <CopyKey itemKey={node.key} />
        <Badge variant="outline">{KINDS[node.kind]}</Badge>
      </div>
      <Input
        aria-label="Title"
        className="font-heading font-semibold text-lg"
        onBlur={() => void commit()}
        onChange={(event) => setDraft(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === "Enter") event.currentTarget.blur();
          if (event.key === "Escape" && draft !== null) {
            event.stopPropagation();
            setDraft(null);
          }
        }}
        value={draft ?? pending ?? node.title}
      />
      {error ? (
        <p className="text-destructive-foreground text-xs" role="alert">
          {error}
        </p>
      ) : null}
    </div>
  );
}
