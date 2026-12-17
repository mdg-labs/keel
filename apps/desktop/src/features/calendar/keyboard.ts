import { type KeyboardEvent as ReactKeyboardEvent, useRef } from "react";
import { KEYMAP, SEQUENCE_TIMEOUT_MS, stepsOf } from "@/features/commands/keymap";
import { stepOf } from "@/features/commands/shortcuts";
import type { LocalDate } from "@/lib/bindings.gen";
import type { DayCommand } from "./calendar-days";

/** What a key of the keymap's `calendar` scope asks of the day that has the focus. */
export type CalendarCommand = DayCommand | "open-day";

const PREFIX = "calendar:";

const COMMANDS: ReadonlyMap<string, CalendarCommand> = new Map(
  KEYMAP.filter((binding) => binding.scope === "calendar").flatMap((binding) =>
    binding.keys.map((keys): [string, CalendarCommand] => [
      keys,
      binding.id.slice(PREFIX.length) as CalendarCommand,
    ]),
  ),
);

/**
 * The pairs of steps of the global sequences (`g` then `c`). A key of the calendar that ends one
 * of them, pressed right after its first step, belongs to the shortcut layer.
 */
const GLOBAL_PAIRS: ReadonlySet<string> = new Set(
  KEYMAP.filter((binding) => binding.scope === "global").flatMap((binding) =>
    binding.keys.flatMap((keys) => {
      const [first, second] = stepsOf(keys);
      return second === undefined ? [] : [`${first} ${second}`];
    }),
  ),
);

/** A day cell of the calendar (`WeekRow`). */
const DAY = "[data-slot=calendar-day]";

/**
 * The keyboard of the calendar's days, for the element that holds them (`onKeyDown`). A day cell
 * is the focus target for the keys of the `calendar` scope; a press that comes from anything else
 * in the calendar (a chip, "+N more") belongs to that control. The key is taken even where it
 * does nothing. `onCommand` is told the command and the day that had the focus.
 */
export function useDayKeys(onCommand: (command: CalendarCommand, day: LocalDate) => void) {
  const previous = useRef({ step: "", at: 0 });
  return (event: ReactKeyboardEvent<HTMLElement>) => {
    const target = event.target;
    if (!(target instanceof HTMLElement) || !target.matches(DAY)) return;
    if (event.defaultPrevented || event.nativeEvent.isComposing) return;
    const step = stepOf(event.nativeEvent);
    const before = previous.current;
    previous.current = { step, at: event.timeStamp };
    const command = COMMANDS.get(step);
    if (!command) return;
    // `g` then `c` goes to the calendar: the second key is the layer's, not a move to the next day.
    if (
      event.timeStamp - before.at < SEQUENCE_TIMEOUT_MS &&
      GLOBAL_PAIRS.has(`${before.step} ${step}`)
    ) {
      return;
    }
    event.preventDefault();
    if (event.repeat && command === "open-day") return;
    onCommand(command, target.dataset.day as LocalDate);
  };
}
