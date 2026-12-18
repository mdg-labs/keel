import { Button } from "@/components/ui/button";
import { RadioGroupPrimitive, RadioPrimitive } from "@/components/ui/radio-group";
import { SegmentedControl, SegmentedControlItem } from "@/components/ui/segmented-control";
import type { GanttScale } from "./gantt-search";

/** The type of a control of the toolbar: UI size, and the 24 px items a 28 px segmented control is made of. */
const SWITCH_ITEM = "h-6 text-ui sm:h-6 sm:text-ui";

const SCALES: readonly { scale: GanttScale; name: string }[] = [
  { scale: "day", name: "Day" },
  { scale: "week", name: "Week" },
  { scale: "month", name: "Month" },
];

/**
 * The scale of the timeline and the button that scrolls it to today (docs/design.md section
 * 6.12), two controls of the toolbar. The scale is a setting of the view and changes no data;
 * "Today" does nothing while there is no chart, and says so by being disabled.
 */
export function GanttControls({
  scale,
  onScale,
  onToday,
  charted,
}: {
  scale: GanttScale;
  onScale: (scale: GanttScale) => void;
  onToday: () => void;
  /** Whether a chart is shown for "Today" to scroll. */
  charted: boolean;
}) {
  return (
    <>
      <SegmentedControl
        aria-label="Timeline scale"
        className="shrink-0 rounded-md"
        render={
          <RadioGroupPrimitive
            onValueChange={(value) => {
              const next = SCALES.find((entry) => entry.scale === value);
              if (next) onScale(next.scale);
            }}
            value={scale}
          />
        }
        size="sm"
      >
        {SCALES.map(({ scale: value, name }) => (
          <SegmentedControlItem
            className={SWITCH_ITEM}
            key={value}
            render={<RadioPrimitive.Root value={value} />}
          >
            {name}
          </SegmentedControlItem>
        ))}
      </SegmentedControl>
      <Button
        className="shrink-0 text-ui sm:text-ui"
        disabled={!charted}
        onClick={onToday}
        size="sm"
        variant="ghost"
      >
        Today
      </Button>
    </>
  );
}
