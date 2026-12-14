import { useState } from "react";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { CheckboxGroup } from "@/components/ui/checkbox-group";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Radio, RadioGroup } from "@/components/ui/radio-group";
import type { NodeKind, PersonId, Priority, StatusCategory, StatusId } from "@/lib/bindings.gen";
import {
  CATEGORIES,
  type Condition,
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

function bodyOf(condition: Condition): ConditionBody {
  const body: Condition = { ...condition };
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
            <Label key={candidate.op}>
              <Radio value={candidate.op} />
              {candidate.label}
            </Label>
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
function withStale<T extends string>(offered: readonly T[], chosen: readonly T[]): T[] {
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
  initial?: Condition;
  lookups: FilterLookups;
  onApply: (condition: Condition) => void;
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
          {options.map((id) => (
            <Label key={id}>
              <Checkbox value={id} />
              {statusLabel(id, lookups)}
            </Label>
          ))}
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
            <Label key={category}>
              <Checkbox value={category} />
              {CATEGORY_LABELS[category]}
            </Label>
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
            <Label key={kind}>
              <Checkbox value={kind} />
              {KIND_LABELS[kind]}
            </Label>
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
        <div className="flex flex-col gap-3">
          <Label>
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
            Unassigned
          </Label>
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
              <Label key={id}>
                <Checkbox value={id} />
                {personLabel(id, lookups)}
              </Label>
            ))}
          </CheckboxGroup>
        </div>
      );
      break;
    }
    case "priority": {
      const none = body.none === true;
      fields = (
        <div className="flex flex-col gap-3">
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
              <Label key={priority}>
                <Checkbox value={priority} />
                {PRIORITY_LABELS[priority]}
              </Label>
            ))}
          </CheckboxGroup>
          <Label>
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
            No priority
          </Label>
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
      className="flex w-64 max-w-full flex-col gap-3"
      onSubmit={(event) => {
        event.preventDefault();
        apply();
      }}
    >
      <p className="font-medium text-sm">{FIELD_LABELS[body.field]}</p>
      <div className="flex max-h-64 flex-col gap-3 overflow-y-auto">{fields}</div>
      <Label>
        <Checkbox checked={negate} onCheckedChange={(checked) => setNegate(checked === true)} />
        Negate this condition
      </Label>
      <Button disabled={!complete} size="sm" type="submit">
        Apply
      </Button>
    </form>
  );
}
