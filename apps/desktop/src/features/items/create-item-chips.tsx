import { SearchIcon } from "lucide-react";
import { type ReactElement, type ReactNode, useEffect, useRef, useState } from "react";
import { AvatarStack, ChipButton } from "@/components/marks";
import { Button } from "@/components/ui/button";
import { Calendar } from "@/components/ui/calendar";
import {
  Combobox,
  ComboboxEmpty,
  ComboboxInput,
  ComboboxItem,
  ComboboxList,
  ComboboxPopup,
  ComboboxTrigger,
} from "@/components/ui/combobox";
import { Popover, PopoverPopup, PopoverTrigger } from "@/components/ui/popover";
import { Select, SelectItem, SelectPopup, SelectPrimitive } from "@/components/ui/select";
import type { LocalDate, PersonId, Person_Serialize } from "@/lib/bindings.gen";
import { DELETED_PERSON } from "./assignees";

/** What a chip and its list show for one choice: the name, and the mark that goes before it. */
export type Choice = { value: string; label: string; mark?: ReactNode };

/** What a chip with nothing chosen reads: the property's name, muted. */
function Empty({ property }: { property: string }) {
  return <span className="min-w-0 truncate text-muted-foreground">{property}</span>;
}

function ChoiceLabel({ choice }: { choice: Choice }) {
  return (
    <span className="flex min-w-0 items-center gap-2">
      {choice.mark ? (
        <span aria-hidden className="inline-flex shrink-0">
          {choice.mark}
        </span>
      ) : null}
      <span className="min-w-0 truncate">{choice.label}</span>
    </span>
  );
}

const CHIP_FIT = "min-w-0 max-w-56 aria-invalid:border-destructive/64";

/**
 * A property that has one value out of a list, as a chip that opens the list. The chip shows the
 * chosen value's mark and name; with nothing chosen it reads `property` in muted text. Its
 * accessible name is "Property: value". `emptyValue` is the choice that means no value (it reads
 * as nothing chosen too).
 *
 * When the value the chip showed is no longer one of `choices` (the entry was deleted while the
 * list was open elsewhere), the select puts a value of its own back and reports it like a choice;
 * that report is dropped, so `onChange` only ever carries what the user picked.
 */
export function ChoiceChip({
  property,
  value,
  choices,
  onChange,
  emptyMark,
  emptyValue,
  invalid = false,
  describedBy,
}: {
  property: string;
  value: string | null;
  choices: readonly Choice[];
  onChange: (value: string) => void;
  emptyMark?: ReactNode;
  emptyValue?: string;
  invalid?: boolean;
  describedBy?: string | undefined;
}) {
  const chosen = value === null || value === emptyValue ? undefined : choices.find((c) => c.value === value);
  // The value the select holds is the one of the last render that was shown; an effect of this
  // component runs after the select's own, which is where it notices a missing item.
  const held = useRef(value);
  useEffect(() => {
    held.current = value;
  }, [value]);
  return (
    <Select
      items={choices.map(({ value: id, label }) => ({ value: id, label }))}
      onValueChange={(next, details) => {
        const heldGone = held.current !== null && !choices.some((c) => c.value === held.current);
        if (heldGone && details.reason === "none") {
          details.cancel();
          return;
        }
        if (next !== null && next !== value) onChange(next);
      }}
      value={value}
    >
      <SelectPrimitive.Trigger
        render={
          <ChipButton
            aria-describedby={describedBy}
            aria-invalid={invalid || undefined}
            aria-label={`${property}: ${chosen ? chosen.label : "none"}`}
            className={CHIP_FIT}
            icon={chosen ? chosen.mark : emptyMark}
          />
        }
      >
        {chosen ? <span className="min-w-0 truncate">{chosen.label}</span> : <Empty property={property} />}
      </SelectPrimitive.Trigger>
      <SelectPopup alignItemWithTrigger={false}>
        {choices.map((choice) => (
          <SelectItem key={choice.value} value={choice.value}>
            <ChoiceLabel choice={choice} />
          </SelectItem>
        ))}
      </SelectPopup>
    </Select>
  );
}

/** The name of a person for a chip: "deleted person" for one that is deleted or unknown. */
export function personLabel(person: Person_Serialize | undefined): string {
  return person && !person.tombstone ? person.display_name : DELETED_PERSON;
}

/**
 * The people of an item, as a chip that opens the list of the workspace's people, any number of
 * which can be ticked. A search field at the top of the list, focused when it opens, narrows the
 * people by name the way the detail panel's assignee editor does. The chip shows the avatar stack
 * and the name (or the count); with nobody chosen it reads "Assignees" in muted text.
 */
export function AssigneesChip({
  value,
  people,
  onChange,
}: {
  value: readonly PersonId[];
  people: ReadonlyMap<PersonId, Person_Serialize>;
  onChange: (people: PersonId[]) => void;
}) {
  const options = [...people.values()].filter((person) => !person.tombstone).map((person) => person.id);
  const names = value.map((id) => personLabel(people.get(id)));
  const summary = value.length > 1 ? `${value.length} people` : (names[0] ?? null);
  return (
    <Combobox
      items={options}
      itemToStringLabel={(id: PersonId) => personLabel(people.get(id))}
      multiple
      onValueChange={(next: PersonId[]) => onChange(next)}
      value={[...value]}
    >
      <ComboboxTrigger
        render={
          <ChipButton
            aria-label={`Assignees: ${names.length > 0 ? names.join(", ") : "none"}`}
            className={CHIP_FIT}
            icon={
              <AvatarStack
                people={value.map((id) => ({ id, name: personLabel(people.get(id)) }))}
              />
            }
          />
        }
      >
        {summary ? <span className="min-w-0 truncate">{summary}</span> : <Empty property="Assignees" />}
      </ComboboxTrigger>
      <ComboboxPopup aria-label="Assignees">
        <div className="border-b p-2">
          <ComboboxInput
            aria-label="Search people"
            placeholder="Search people"
            showTrigger={false}
            startAddon={<SearchIcon />}
          />
        </div>
        <ComboboxEmpty>No people found.</ComboboxEmpty>
        <ComboboxList>
          {(id: PersonId) => (
            <ComboboxItem key={id} value={id}>
              {personLabel(people.get(id))}
            </ComboboxItem>
          )}
        </ComboboxList>
      </ComboboxPopup>
    </Combobox>
  );
}

const dayFormat = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeZone: "UTC" });
const LOCAL_DATE = /^(\d{4})-(\d{2})-(\d{2})$/;

/** The calendar day a date-only value names, as a local date; `null` if it is not one. */
function parseDay(value: LocalDate): Date | null {
  const match = LOCAL_DATE.exec(value);
  if (!match) return null;
  const [year, month, day] = [Number(match[1]), Number(match[2]), Number(match[3])];
  const date = new Date(year, month - 1, day);
  const valid =
    date.getFullYear() === year && date.getMonth() === month - 1 && date.getDate() === day;
  return valid ? date : null;
}

function toDay(date: Date): LocalDate {
  const pad = (n: number, width: number) => String(n).padStart(width, "0");
  return `${pad(date.getFullYear(), 4)}-${pad(date.getMonth() + 1, 2)}-${pad(date.getDate(), 2)}`;
}

/** A date-only value as the calendar day it names in any time zone. */
export function formatDay(value: LocalDate): string {
  const parsed = new Date(`${value}T00:00:00Z`);
  return Number.isNaN(parsed.getTime()) ? value : dayFormat.format(parsed);
}

/**
 * A date-only property: `trigger` is the element that opens a calendar; picking a day sets it and
 * closes the calendar, "Clear" removes the date (`null`).
 */
export function DatePopover({
  label,
  value,
  onChange,
  trigger,
  children,
}: {
  label: string;
  value: LocalDate | null;
  onChange: (date: LocalDate | null) => void;
  trigger: ReactElement;
  children: ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const selected = value === null ? undefined : (parseDay(value) ?? undefined);
  return (
    <Popover onOpenChange={setOpen} open={open}>
      <PopoverTrigger render={trigger}>{children}</PopoverTrigger>
      <PopoverPopup align="start">
        <Calendar
          defaultMonth={selected}
          mode="single"
          onSelect={(day) => {
            if (!day) return;
            setOpen(false);
            const next = toDay(day);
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

/** A date property as a chip that opens a calendar; with no date it reads `property` in muted text. */
export function DateChip({
  property,
  icon,
  value,
  onChange,
}: {
  property: string;
  icon: ReactNode;
  value: LocalDate | null;
  onChange: (date: LocalDate | null) => void;
}) {
  return (
    <DatePopover
      label={property}
      onChange={onChange}
      trigger={
        <ChipButton
          aria-label={`${property}: ${value === null ? "none" : formatDay(value)}`}
          className={CHIP_FIT}
          icon={icon}
        />
      }
      value={value}
    >
      {value === null ? (
        <Empty property={property} />
      ) : (
        <time className="truncate" dateTime={value}>
          {formatDay(value)}
        </time>
      )}
    </DatePopover>
  );
}
