import type { Priority } from "@/lib/bindings.gen";
import { cn } from "@/lib/utils";

/** How many of the four bars each level fills. */
const FILLED: Record<Priority | "none", number> = {
  none: 0,
  low: 1,
  medium: 2,
  high: 3,
  urgent: 4,
};

const FILL: Record<Priority, string> = {
  low: "fill-priority-low",
  medium: "fill-priority-medium",
  high: "fill-priority-high",
  urgent: "fill-priority-urgent",
};

const NAMES: Record<Priority | "none", string> = {
  none: "No priority",
  low: "Low priority",
  medium: "Medium priority",
  high: "High priority",
  urgent: "Urgent priority",
};

/** Bar `i` of four: 2.5 wide, 1 apart, each 3 taller than the one before, on the bottom edge. */
function bar(index: number) {
  const height = 4 + index * 3;
  return { x: 0.5 + index * 3.5, y: 14 - height, height };
}

/**
 * A priority as four bars, 14 px: none, one, two, three or all four are filled, in the
 * priority's colour. A bar that is not filled is an outline in the muted colour, so the level
 * reads from the shapes as well as from the colour. `label` is the accessible name and defaults
 * to the level's ("High priority"); `null` is no priority. `muted` draws the filled bars in the
 * muted colour instead, for the card of a done item.
 */
export function PriorityMark({
  priority,
  label,
  muted,
  className,
}: {
  priority: Priority | null;
  label?: string;
  muted?: boolean;
  className?: string;
}) {
  const level = priority ?? "none";
  const filled = FILLED[level];
  return (
    <svg
      aria-label={label ?? NAMES[level]}
      className={cn("size-3.5 shrink-0", className)}
      data-priority={level}
      data-slot="priority-mark"
      role="img"
      viewBox="0 0 14 14"
    >
      {[0, 1, 2, 3].map((index) => {
        const { x, y, height } = bar(index);
        const on = index < filled && priority !== null;
        return on ? (
          <rect
            className={muted ? "fill-muted-foreground" : FILL[priority]}
            data-filled="true"
            height={height}
            key={index}
            rx="0.75"
            width="2.5"
            x={x}
            y={y}
          />
        ) : (
          <rect
            className="fill-none stroke-muted-foreground"
            data-filled="false"
            height={height - 1}
            key={index}
            rx="0.5"
            strokeWidth="1"
            width="1.5"
            x={x + 0.5}
            y={y + 0.5}
          />
        );
      })}
    </svg>
  );
}
