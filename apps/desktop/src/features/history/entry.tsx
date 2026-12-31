import {
  CircleDotIcon,
  MoveIcon,
  type LucideIcon,
  PaperclipIcon,
  PencilIcon,
  PlusIcon,
  Trash2Icon,
  Undo2Icon,
  UsersIcon,
  WaypointsIcon,
} from "lucide-react";
import type { ReactNode } from "react";
import { Badge } from "@/components/ui/badge";
import { Tooltip, TooltipPopup, TooltipTrigger } from "@/components/ui/tooltip";
import type { FieldChange_Serialize, HistoryEntry_Serialize } from "@/lib/bindings.gen";
import {
  DESCRIPTION_EDITED,
  describeChange,
  descriptionSize,
  entryContent,
  type EntryKind,
  entryKind,
} from "./change-formatters";
import { formatRelative, formatTimestamp } from "./format-time";
import type { HistoryNames } from "./use-history-names";
import { useNow } from "./use-now";

/** The icon of an entry says what kind of change it is. */
const KIND_ICONS: Record<EntryKind, LucideIcon> = {
  created: PlusIcon,
  edited: PencilIcon,
  moved: MoveIcon,
  status: CircleDotIcon,
  people: UsersIcon,
  attachment: PaperclipIcon,
  dependency: WaypointsIcon,
  deleted: Trash2Icon,
  restored: Undo2Icon,
};

/** Who made the change: the person's name, or what is known when the author was not established. */
export function authorName(entry: HistoryEntry_Serialize, names: HistoryNames): string {
  if (entry.attribution === "unknown") return "Unknown author";
  if (entry.author_kind === "system") return "System";
  return names.person(entry.author);
}

/**
 * A change as the formatters word it: `Label: value` with the label muted and the value not, and an
 * edit of the description with its size muted.
 */
function ChangeText({ change, names }: { change: FieldChange_Serialize; names: HistoryNames }) {
  if (change.field === "description") {
    const size = descriptionSize(change);
    return (
      <span className="text-foreground">
        {DESCRIPTION_EDITED}
        {size === null ? null : <span className="text-muted-foreground"> ({size})</span>}
      </span>
    );
  }
  const text = describeChange(change, names);
  const at = text.indexOf(": ");
  if (at < 0) return <span className="text-foreground">{text}</span>;
  return (
    <span className="text-foreground">
      <span className="text-muted-foreground">{text.slice(0, at + 2)}</span>
      {text.slice(at + 2)}
    </span>
  );
}

/**
 * One entry of a history, a line of a timeline: an icon for the kind of change on a hairline, then
 * who (the name, and "agent" when an agent made it), when (relative; the exact time and the client
 * in a tooltip, in visually hidden text and the exact time in `datetime`) and what happened, said
 * once (`entryContent`): a single change that needs no summary takes the summary's line. The
 * relative time follows the clock while the entry is on screen. The item's History tab and the
 * workspace activity feed show entries through this component; the feed names what the entry is
 * about in `subject`, which the History tab, being about one item, leaves out.
 */
export function HistoryEntryView({
  entry,
  names,
  subject,
}: {
  entry: HistoryEntry_Serialize;
  names: HistoryNames;
  subject?: ReactNode;
}) {
  const Icon = KIND_ICONS[entryKind(entry)];
  const now = useNow();
  const { summary, changes } = entryContent(entry);
  const single = summary === null && changes.length === 1 ? changes[0] : undefined;
  const listed = single ? [] : changes;
  // What the command did leads; a change that stands for it follows what it is about.
  const head =
    summary === null
      ? [subject, single ? <ChangeText change={single} names={names} /> : null]
      : [summary, subject];
  return (
    <li className="group/entry flex gap-2.5" data-slot="history-entry">
      <div className="flex w-3.5 shrink-0 flex-col items-center pt-1">
        <Icon aria-hidden className="size-3.5 shrink-0 text-muted-foreground" />
        <span
          aria-hidden
          className="mt-1 w-px flex-1 bg-border group-last/entry:hidden"
          data-slot="history-line"
        />
      </div>
      <div className="flex min-w-0 flex-1 flex-col gap-0.5 pb-4 group-last/entry:pb-0">
        <div className="flex flex-wrap items-center gap-x-1.5 gap-y-0.5">
          <span className="font-medium text-foreground text-ui">{authorName(entry, names)}</span>
          {entry.author_kind === "agent" ? <Badge variant="outline">agent</Badge> : null}
          <Tooltip>
            <TooltipTrigger
              render={
                <time
                  className="ml-auto text-muted-foreground text-xs tabular-nums"
                  dateTime={new Date(entry.ts).toISOString()}
                />
              }
            >
              {formatRelative(entry.ts, now)}
            </TooltipTrigger>
            <TooltipPopup>
              {formatTimestamp(entry.ts)} · via {entry.client}
            </TooltipPopup>
          </Tooltip>
          <span className="sr-only">
            {formatTimestamp(entry.ts)}, written by the {entry.client} client
          </span>
        </div>
        {head[0] || head[1] ? (
          <p className="text-muted-foreground text-xs leading-4">
            {head[0]}
            {head[0] && head[1] ? <> &middot; </> : null}
            {head[1]}
          </p>
        ) : null}
        {listed.length > 0 ? (
          <ul className="flex flex-col gap-0.5 text-foreground text-xs leading-4">
            {listed.map((change, index) => (
              <li key={`${change.field}:${index}`}>
                <ChangeText change={change} names={names} />
              </li>
            ))}
          </ul>
        ) : null}
      </div>
    </li>
  );
}
