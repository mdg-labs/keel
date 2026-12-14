import { CalendarIcon } from "lucide-react";
import { type ReactElement, useState } from "react";
import { Button } from "@/components/ui/button";
import { Calendar } from "@/components/ui/calendar";
import { Popover, PopoverPopup, PopoverTrigger } from "@/components/ui/popover";
import type { LocalDate } from "@/lib/bindings.gen";
import { useReadOnly } from "@/lib/read-only";

const dateFormat = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeZone: "UTC" });

const LOCAL_DATE = /^(\d{4})-(\d{2})-(\d{2})$/;

/** The calendar day a date-only value names (open question Q11), as a local date; null if it is not one. */
export function parseLocalDate(value: LocalDate): Date | null {
  const match = LOCAL_DATE.exec(value);
  if (!match) return null;
  const [year, month, day] = [Number(match[1]), Number(match[2]), Number(match[3])];
  const date = new Date(year, month - 1, day);
  const valid =
    date.getFullYear() === year && date.getMonth() === month - 1 && date.getDate() === day;
  return valid ? date : null;
}

/** The date-only value of the day `date` falls on in the local time zone. */
export function toLocalDate(date: Date): LocalDate {
  const pad = (n: number, width: number) => String(n).padStart(width, "0");
  return `${pad(date.getFullYear(), 4)}-${pad(date.getMonth() + 1, 2)}-${pad(date.getDate(), 2)}`;
}

/** A date-only value as the calendar day it names in any time zone. */
export function formatLocalDate(value: LocalDate): string {
  const parsed = new Date(`${value}T00:00:00Z`);
  return Number.isNaN(parsed.getTime()) ? value : dateFormat.format(parsed);
}

/**
 * A date-only field of an item: a button that shows the day and opens a calendar; picking a day
 * sets it, "Clear" removes it (`null`). `trigger` renders a caller's own element as the button
 * (a list cell), and `open` and `onOpenChange` let the caller control the popover. The button is
 * disabled, and the calendar stays closed, in a read-only workspace.
 */
export function DateEditor({
  label,
  value,
  onChange,
  trigger,
  open: controlledOpen,
  onOpenChange,
}: {
  label: string;
  value: LocalDate | null;
  onChange: (date: LocalDate | null) => void;
  trigger?: ReactElement;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
}) {
  const readOnly = useReadOnly();
  const [ownOpen, setOwnOpen] = useState(false);
  const open = !readOnly && (controlledOpen ?? ownOpen);
  const setOpen = (next: boolean) => {
    setOwnOpen(next);
    onOpenChange?.(next);
  };
  const selected = value === null ? undefined : (parseLocalDate(value) ?? undefined);
  return (
    <Popover onOpenChange={setOpen} open={open}>
      {trigger ? (
        <PopoverTrigger disabled={readOnly} render={trigger} />
      ) : (
        <PopoverTrigger
          disabled={readOnly}
          render={
            <Button
              aria-label={label}
              className="w-full justify-start font-normal"
              variant="outline"
            />
          }
        >
          <CalendarIcon />
          {value === null ? (
            <span className="text-muted-foreground">No date</span>
          ) : (
            <time dateTime={value}>{formatLocalDate(value)}</time>
          )}
        </PopoverTrigger>
      )}
      <PopoverPopup align="start">
        <Calendar
          defaultMonth={selected}
          mode="single"
          onSelect={(day) => {
            if (!day) return;
            setOpen(false);
            const next = toLocalDate(day);
            if (next !== value) onChange(next);
          }}
          selected={selected}
        />
        {value !== null ? (
          <Button
            className="w-full"
            onClick={() => {
              setOpen(false);
              onChange(null);
            }}
            size="sm"
            variant="ghost"
          >
            Clear {label.toLowerCase()}
          </Button>
        ) : null}
      </PopoverPopup>
    </Popover>
  );
}
