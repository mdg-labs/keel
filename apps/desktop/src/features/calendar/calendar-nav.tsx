import { ChevronLeftIcon, ChevronRightIcon } from "lucide-react";
import { Button } from "@/components/ui/button";
import { RadioGroupPrimitive, RadioPrimitive } from "@/components/ui/radio-group";
import { SegmentedControl, SegmentedControlItem } from "@/components/ui/segmented-control";
import { Tooltip, TooltipPopup, TooltipTrigger } from "@/components/ui/tooltip";
import type { LocalDate } from "@/lib/bindings.gen";
import { firstDayOfWeek, type Layout, rangeLabel, stepAnchor } from "./calendar-days";

/** The type of a control of the row: UI size, and the 24 px items a 28 px segmented control is made of. */
const SWITCH_ITEM = "h-6 text-ui sm:h-6 sm:text-ui";

const LAYOUTS: readonly { layout: Layout; name: string }[] = [
  { layout: "month", name: "Month" },
  { layout: "week", name: "Week" },
];

/**
 * The calendar's navigation row (docs/design.md section 6.11), its first element, above the
 * weekday names: the choice of layout, previous and next, "Today" and the range shown. `onAnchor`
 * is given the day the range is around, or `null` for today. The row does not wrap or scroll and
 * needs about 250 px, so every control is in view at any width the app is used at.
 */
export function CalendarNav({
  layout,
  anchor,
  onLayout,
  onAnchor,
}: {
  layout: Layout;
  anchor: LocalDate;
  onLayout: (layout: Layout) => void;
  onAnchor: (anchor: LocalDate | null) => void;
}) {
  const unit = layout === "month" ? "month" : "week";
  return (
    <div
      aria-label="Calendar navigation"
      className="flex h-10 shrink-0 items-center gap-2 border-b bg-background px-3"
      data-slot="calendar-nav"
      role="group"
    >
      <SegmentedControl
        aria-label="Calendar layout"
        className="shrink-0 rounded-md"
        render={
          <RadioGroupPrimitive
            onValueChange={(value) => onLayout(value === "week" ? "week" : "month")}
            value={layout}
          />
        }
        size="sm"
      >
        {LAYOUTS.map(({ layout: value, name }) => (
          <SegmentedControlItem
            className={SWITCH_ITEM}
            key={value}
            render={<RadioPrimitive.Root value={value} />}
          >
            {name}
          </SegmentedControlItem>
        ))}
      </SegmentedControl>
      <div className="flex shrink-0 items-center gap-0.5">
        {([-1, 1] as const).map((direction) => {
          const label = `${direction < 0 ? "Previous" : "Next"} ${unit}`;
          return (
            <Tooltip key={direction}>
              <TooltipTrigger
                render={
                  <Button
                    aria-label={label}
                    onClick={() => onAnchor(stepAnchor(layout, anchor, direction))}
                    size="icon-sm"
                    variant="ghost"
                  />
                }
              >
                {direction < 0 ? (
                  <ChevronLeftIcon className="size-3.5" />
                ) : (
                  <ChevronRightIcon className="size-3.5" />
                )}
              </TooltipTrigger>
              <TooltipPopup side="bottom">{label}</TooltipPopup>
            </Tooltip>
          );
        })}
      </div>
      <Button
        className="shrink-0 text-ui sm:text-ui"
        onClick={() => onAnchor(null)}
        size="sm"
        variant="ghost"
      >
        Today
      </Button>
      <h2
        aria-live="polite"
        className="min-w-0 truncate whitespace-nowrap font-semibold text-title tabular-nums"
        data-slot="calendar-range"
      >
        {rangeLabel(layout, anchor, firstDayOfWeek())}
      </h2>
    </div>
  );
}
