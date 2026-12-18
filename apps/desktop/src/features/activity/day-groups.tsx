import { type ReactNode, useMemo } from "react";
import { HistoryEntryView } from "@/features/history/entry";
import { entryKey } from "@/features/history/use-history-pages";
import type { HistoryNames } from "@/features/history/use-history-names";
import { useNow } from "@/features/history/use-now";
import type { HistoryEntry_Serialize } from "@/lib/bindings.gen";
import { dependencyEnds, EntitySubject } from "./entity-subject";

export type DayGroup = {
  /** The local calendar day, `YYYY-MM-DD`. */
  day: string;
  /** The start of that local day, UTC milliseconds. */
  start: number;
  entries: HistoryEntry_Serialize[];
};

const two = (value: number) => String(value).padStart(2, "0");

/** The local calendar day a timestamp falls on (Q11: times are shown in the viewer's zone). */
export function localDay(ts: number): string {
  const at = new Date(ts);
  return `${at.getFullYear()}-${two(at.getMonth() + 1)}-${two(at.getDate())}`;
}

/**
 * The entries in groups of one local day each, in the order the entries come in: the days of a
 * feed that is newest first are newest first too, and so are the entries inside a day.
 */
export function groupByDay(entries: readonly HistoryEntry_Serialize[]): DayGroup[] {
  const groups = new Map<string, DayGroup>();
  for (const entry of entries) {
    const day = localDay(entry.ts);
    let group = groups.get(day);
    if (!group) {
      const at = new Date(entry.ts);
      group = { day, start: new Date(at.getFullYear(), at.getMonth(), at.getDate()).getTime(), entries: [] };
      groups.set(day, group);
    }
    group.entries.push(entry);
  }
  return [...groups.values()];
}

/** "Today", "Yesterday", or the day with its weekday (and the year when it is not this year's). */
export function dayLabel(group: DayGroup, now: number, locale?: string): string {
  const today = localDay(now);
  if (group.day === today) return "Today";
  const before = new Date(now);
  before.setDate(before.getDate() - 1);
  if (group.day === localDay(before.getTime())) return "Yesterday";
  const sameYear = new Date(group.start).getFullYear() === new Date(now).getFullYear();
  return new Intl.DateTimeFormat(locale, {
    weekday: "long",
    month: "long",
    day: "numeric",
    year: sameYear ? undefined : "numeric",
  }).format(group.start);
}

/**
 * Whether the feed leaves the field changes of an entry out: the ones the history could not place
 * (their raw changes say nothing a reader can use), and a dependency's, which are the IDs of its
 * two items and are shown as their keys in the subject.
 */
function hidesChanges(entry: HistoryEntry_Serialize): boolean {
  return entry.entity.type === "unplaced" || entry.entity.type === "dependency";
}

/**
 * The entries of the feed under a heading for each local day. Each day is a timeline of its own,
 * and each entry says which entity it is about.
 */
export function DayGroups({
  entries,
  names,
}: {
  entries: readonly HistoryEntry_Serialize[];
  names: HistoryNames;
}): ReactNode {
  const groups = useMemo(() => groupByDay(entries), [entries]);
  const ends = useMemo(() => dependencyEnds(entries), [entries]);
  const now = useNow();
  return (
    <div className="flex flex-col gap-5">
      {groups.map((group) => (
        <section aria-labelledby={`activity-day-${group.day}`} data-slot="activity-day" key={group.day}>
          <h2 className="mb-3 font-semibold text-foreground text-ui" id={`activity-day-${group.day}`}>
            <time dateTime={group.day}>{dayLabel(group, now)}</time>
          </h2>
          <ol className="flex flex-col">
            {group.entries.map((entry) => (
              <HistoryEntryView
                entry={hidesChanges(entry) ? { ...entry, changes: [] } : entry}
                key={entryKey(entry)}
                names={names}
                subject={<EntitySubject ends={ends} entity={entry.entity} names={names} />}
              />
            ))}
          </ol>
        </section>
      ))}
    </div>
  );
}
