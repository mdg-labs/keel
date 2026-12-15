import { type ReactNode, useState } from "react";
import { KindIcon, PriorityMark, StatusMark } from "@/components/marks";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { CheckboxGroup } from "@/components/ui/checkbox-group";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Radio, RadioGroup } from "@/components/ui/radio-group";
import type { NodeKind, PersonId, Priority, StatusCategory, StatusId } from "@/lib/bindings.gen";
import {
  CATEGORIES,
  type BuiltinCondition,
  type ConditionBody,
  type ConditionField,
  type DateCondition,
  isComplete,
  isLocalDate,
  ITEM_KINDS,
  PRIORITIES,
} from "./ast";
import {
  CATEGORY_LABELS,
  FIELD_LABELS,
  type FilterLookups,
  KIND_LABELS,
  personLabel,
  PRIORITY_LABELS,
  statusLabel,
} from "./describe";

/** An option of an editor, as a row of the menu pattern (docs/design.md section 6.7): 32 px high, UI size, the control, a 14 px mark, then the name. */
export function OptionRow({
  control,
  mark,
  children,
}: {
  control: ReactNode;
  mark?: ReactNode;
  children: ReactNode;
}) {
  return (
    <Label className="min-h-8 w-full cursor-pointer rounded-sm px-2 font-normal text-ui hover:bg-accent sm:text-ui">
      {control}
      {mark ? (
        <span aria-hidden className="inline-flex text-muted-foreground">
          {mark}
        </span>
      ) : null}
      {children}
    </Label>
  );
}

/** The condition a field starts from in the editor: nothing chosen yet. */
export function emptyBody(field: ConditionField): ConditionBody {
  switch (field) {
    case "status":
    case "category":
    case "kind":
      return { field, is: [] };
    case "assignee":
      return { field, is: [] };
    case "priority":
      return { field, is: [] };
    case "start":
    case "due":
      return { field, date: { op: "before", date: "" } };
    case "title":
      return { field, contains: "" };
  }
}

function bodyOf(condition: BuiltinCondition): ConditionBody {
  const body: BuiltinCondition = { ...condition };
  delete body.not;
  return body;
}

const DATE_OPS: { op: DateCondition["op"]; label: string; only?: ConditionField }[] = [
  { op: "before", label: "Before a date" },
  { op: "after", label: "After a date" },
  { op: "between", label: "Between two dates" },
  { op: "empty", label: "Has no date" },
  { op: "overdue", label: "Overdue (before today, not done)", only: "due" },
  { op: "next7", label: "In the next 7 days" },
];

type DateDraft = { op: DateCondition["op"]; date: string; from: string; to: string };

function dateDraftOf(date: DateCondition): DateDraft {
  return {
    op: date.op,
    date: date.op === "before" || date.op === "after" ? date.date : "",
    from: date.op === "between" ? date.from : "",
    to: date.op === "between" ? date.to : "",
  };
}

/** The condition a date draft stands for, `null` while a date it needs is missing. */
function dateOf(draft: DateDraft): DateCondition | null {
  switch (draft.op) {
    case "before":
    case "after":
      return isLocalDate(draft.date) ? { op: draft.op, date: draft.date } : null;
    case "between":
      return isLocalDate(draft.from) && isLocalDate(draft.to)
        ? { op: "between", from: draft.from, to: draft.to }
        : null;
    default:
      return { op: draft.op };
  }
}

function DateFields({
  field,
  draft,
  onChange,
}: {
  field: "start" | "due";
  draft: DateDraft;
  onChange: (draft: DateDraft) => void;
}) {
  return (
    <div className="flex flex-col gap-3">
      <RadioGroup
        aria-label={`${FIELD_LABELS[field]} condition`}
        onValueChange={(op) => onChange({ ...draft, op: op as DateCondition["op"] })}
        value={draft.op}
      >
        {DATE_OPS.filter((candidate) => !candidate.only || candidate.only === field).map(
          (candidate) => (
            <OptionRow control={<Radio value={candidate.op} />} key={candidate.op}>
              {candidate.label}
            </OptionRow>
          ),
        )}
      </RadioGroup>
      {draft.op === "before" || draft.op === "after" ? (
        <Input
          aria-label="Date"
          onChange={(event) => onChange({ ...draft, date: event.target.value })}
          type="date"
          value={draft.date}
        />
      ) : null}
      {draft.op === "between" ? (
        <div className="flex gap-2">
          <Input
            aria-label="From"
            onChange={(event) => onChange({ ...draft, from: event.target.value })}
            type="date"
            value={draft.from}
          />
          <Input
            aria-label="To"
            onChange={(event) => onChange({ ...draft, to: event.target.value })}
            type="date"
            value={draft.to}
          />
        </div>
      ) : null}
    </div>
  );
}

/** The chosen values first as the editor offers them, then those it no longer offers (deleted ones), so they can be unchecked. */
export function withStale<T extends string>(offered: readonly T[], chosen: readonly T[]): T[] {
  return [...offered, ...chosen.filter((value) => !offered.includes(value))];
}

/**
 * Edits one condition: what it looks at, and "negate". `onApply` gets the finished condition once
 * the editor holds a complete one; nothing is sent to the list or the board before that.
 */
export function ConditionEditor({
  field,
  initial,
  lookups,
  onApply,
}: {
  field: ConditionField;
  initial?: BuiltinCondition;
  lookups: FilterLookups;
  onApply: (condition: BuiltinCondition) => void;
}) {
  const [negate, setNegate] = useState(initial?.not === true);
  const [body, setBody] = useState<ConditionBody>(initial ? bodyOf(initial) : emptyBody(field));
  const [date, setDate] = useState<DateDraft>(
    initial && (initial.field === "start" || initial.field === "due")
      ? dateDraftOf(initial.date)
      : dateDraftOf({ op: "before", date: "" }),
  );

  const finished: ConditionBody | null = (() => {
    if (body.field !== "start" && body.field !== "due") return body;
    const parsed = dateOf(date);
    return parsed ? { field: body.field, date: parsed } : null;
  })();
  const complete = finished !== null && isComplete(finished);

  function apply() {
    if (!finished || !complete) return;
    onApply(negate ? { not: true, ...finished } : finished);
  }

  let fields;
  switch (body.field) {
    case "status": {
      const options = withStale(
        lookups.statuses.map((status) => status.id),
        body.is,
      );
      fields = (
        <CheckboxGroup
          aria-label="Statuses"
          onValueChange={(is) => setBody({ field: "status", is: is as StatusId[] })}
          value={body.is}
        >
          {options.map((id) => {
            const status = lookups.statuses.find((candidate) => candidate.id === id);
            return (
              <OptionRow
                control={<Checkbox value={id} />}
                key={id}
                mark={
                  status ? (
                    <StatusMark
                      category={status.category}
                      color={status.color}
                      label={status.name}
                    />
                  ) : undefined
                }
              >
                {statusLabel(id, lookups)}
              </OptionRow>
            );
          })}
        </CheckboxGroup>
      );
      break;
    }
    case "category":
      fields = (
        <CheckboxGroup
          aria-label="Status categories"
          onValueChange={(is) => setBody({ field: "category", is: is as StatusCategory[] })}
          value={body.is}
        >
          {CATEGORIES.map((category) => (
            <OptionRow
              control={<Checkbox value={category} />}
              key={category}
              mark={
                <StatusMark
                  category={category}
                  color="currentColor"
                  label={CATEGORY_LABELS[category]}
                />
              }
            >
              {CATEGORY_LABELS[category]}
            </OptionRow>
          ))}
        </CheckboxGroup>
      );
      break;
    case "kind":
      fields = (
        <CheckboxGroup
          aria-label="Kinds"
          onValueChange={(is) => setBody({ field: "kind", is: is as NodeKind[] })}
          value={body.is}
        >
          {ITEM_KINDS.map((kind) => (
            <OptionRow control={<Checkbox value={kind} />} key={kind} mark={<KindIcon kind={kind} />}>
              {KIND_LABELS[kind]}
            </OptionRow>
          ))}
        </CheckboxGroup>
      );
      break;
    case "assignee": {
      const live = [...lookups.people.values()]
        .filter((person) => !person.tombstone)
        .map((person) => person.id);
      const unassigned = body.unassigned === true;
      fields = (
        <div className="flex flex-col gap-1">
          <OptionRow
            control={
              <Checkbox
                checked={unassigned}
                onCheckedChange={(checked) =>
                  setBody({
                    field: "assignee",
                    is: body.is,
                    ...(checked ? { unassigned: true as const } : {}),
                  })
                }
              />
            }
          >
            Unassigned
          </OptionRow>
          <CheckboxGroup
            aria-label="People"
            onValueChange={(is) =>
              setBody({
                field: "assignee",
                is: is as PersonId[],
                ...(unassigned ? { unassigned: true as const } : {}),
              })
            }
            value={body.is}
          >
            {withStale(live, body.is).map((id) => (
              <OptionRow control={<Checkbox value={id} />} key={id}>
                {personLabel(id, lookups)}
              </OptionRow>
            ))}
          </CheckboxGroup>
        </div>
      );
      break;
    }
    case "priority": {
      const none = body.none === true;
      fields = (
        <div className="flex flex-col gap-1">
          <CheckboxGroup
            aria-label="Priorities"
            onValueChange={(is) =>
              setBody({
                field: "priority",
                is: is as Priority[],
                ...(none ? { none: true as const } : {}),
              })
            }
            value={body.is}
          >
            {PRIORITIES.map((priority) => (
              <OptionRow
                control={<Checkbox value={priority} />}
                key={priority}
                mark={<PriorityMark priority={priority} />}
              >
                {PRIORITY_LABELS[priority]}
              </OptionRow>
            ))}
          </CheckboxGroup>
          <OptionRow
            control={
              <Checkbox
                checked={none}
                onCheckedChange={(checked) =>
                  setBody({
                    field: "priority",
                    is: body.is,
                    ...(checked ? { none: true as const } : {}),
                  })
                }
              />
            }
            mark={<PriorityMark priority={null} />}
          >
            No priority
          </OptionRow>
        </div>
      );
      break;
    }
    case "start":
    case "due":
      fields = <DateFields draft={date} field={body.field} onChange={setDate} />;
      break;
    case "title":
      fields = (
        <Input
          aria-label="Title contains"
          autoFocus
          onChange={(event) => setBody({ field: "title", contains: event.target.value })}
          placeholder="Text in the title"
          value={body.contains}
        />
      );
      break;
  }

  return (
    <form
      className="flex w-64 max-w-full flex-col gap-2"
      onSubmit={(event) => {
        event.preventDefault();
        apply();
      }}
    >
      <p className="px-2 font-medium text-muted-foreground text-xs">{FIELD_LABELS[body.field]}</p>
      <div className="flex max-h-64 flex-col gap-1 overflow-y-auto">{fields}</div>
      <OptionRow
        control={
          <Checkbox checked={negate} onCheckedChange={(checked) => setNegate(checked === true)} />
        }
      >
        Negate this condition
      </OptionRow>
      <Button className="text-ui sm:text-ui" disabled={!complete} size="sm" type="submit">
        Apply
      </Button>
    </form>
  );
}
