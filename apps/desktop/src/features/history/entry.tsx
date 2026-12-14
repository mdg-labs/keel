import { Badge } from "@/components/ui/badge";
import type { AuthorKind, Client, HistoryEntry_Serialize } from "@/lib/bindings.gen";
import { commandLabel, describeChange } from "./change-formatters";
import { formatTimestamp } from "./format-time";
import type { HistoryNames } from "./use-history-names";

const KIND_LABELS: Record<AuthorKind, string> = {
  human: "Human",
  agent: "Agent",
  system: "System",
  unknown: "Unknown",
};

const CLIENT_LABELS: Record<Client, string> = {
  app: "app",
  cli: "cli",
  mcp: "mcp",
  system: "system",
};

/** Who made the change: the person's name, or what is known when the author was not established. */
export function authorName(entry: HistoryEntry_Serialize, names: HistoryNames): string {
  if (entry.attribution === "unknown") return "Unknown author";
  if (entry.author_kind === "system") return "System";
  return names.person(entry.author);
}

/**
 * One entry of a history: who (name, kind, client), when (local time), which command and the
 * field changes it made. The item's History tab and the workspace activity feed show entries
 * through this component.
 */
export function HistoryEntryView({
  entry,
  names,
}: {
  entry: HistoryEntry_Serialize;
  names: HistoryNames;
}) {
  return (
    <li className="flex flex-col gap-1 py-3" data-slot="history-entry">
      <div className="flex flex-wrap items-center gap-2 text-sm">
        <span className="font-medium">{authorName(entry, names)}</span>
        <Badge size="sm" variant="outline">
          {KIND_LABELS[entry.author_kind]}
        </Badge>
        <Badge size="sm" variant="secondary">
          {CLIENT_LABELS[entry.client]}
        </Badge>
        <time className="ml-auto text-muted-foreground text-xs" dateTime={new Date(entry.ts).toISOString()}>
          {formatTimestamp(entry.ts)}
        </time>
      </div>
      <p className="text-muted-foreground text-sm">{commandLabel(entry.command)}</p>
      {entry.changes.length > 0 ? (
        <ul className="flex list-disc flex-col gap-0.5 pl-5 text-sm">
          {entry.changes.map((change, index) => (
            <li key={`${change.field}:${index}`}>{describeChange(change, names)}</li>
          ))}
        </ul>
      ) : null}
    </li>
  );
}
