import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";

export const SINCE_CHOICES = [
  { value: "today", label: "Today", days: 1 },
  { value: "week", label: "7 days", days: 7 },
  { value: "month", label: "30 days", days: 30 },
  { value: "all", label: "All", days: null },
] as const;

export type SinceChoice = (typeof SINCE_CHOICES)[number]["value"];

/**
 * The timestamp (UTC milliseconds) a period starts at, or `null` for every entry: the start of the
 * local day that many days back, counting today, so that the first day of a period is whole and
 * the day groups of the feed do not open on a part of a day.
 */
export function sinceTimestamp(choice: SinceChoice, now: number = Date.now()): number | null {
  const { days } = SINCE_CHOICES.find((candidate) => candidate.value === choice) ?? SINCE_CHOICES[3];
  if (days === null) return null;
  const start = new Date(now);
  // The date first, then the time: on a day whose clock skips midnight the start of the day is
  // later than 00:00, and an hour set before the date moves would be carried onto the earlier day.
  start.setDate(start.getDate() - (days - 1));
  start.setHours(0, 0, 0, 0);
  return start.getTime();
}

function isChoice(value: unknown): value is SinceChoice {
  return SINCE_CHOICES.some((choice) => choice.value === value);
}

/** The period the feed shows: today, the last 7 or 30 days (today included) or everything. */
export function SinceFilter({
  value,
  onChange,
}: {
  value: SinceChoice;
  onChange: (choice: SinceChoice) => void;
}) {
  return (
    <ToggleGroup
      aria-label="Show activity from"
      onValueChange={(next: string[]) => {
        // Pressing the chosen period again yields an empty value; the period stays.
        const picked = next[0];
        if (isChoice(picked)) onChange(picked);
      }}
      size="sm"
      value={[value]}
      variant="outline"
    >
      {SINCE_CHOICES.map((choice) => (
        <ToggleGroupItem key={choice.value} value={choice.value}>
          {choice.label}
        </ToggleGroupItem>
      ))}
    </ToggleGroup>
  );
}
