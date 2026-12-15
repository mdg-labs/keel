import { useState } from "react";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { CheckboxGroup } from "@/components/ui/checkbox-group";
import { Input } from "@/components/ui/input";
import { Radio, RadioGroup } from "@/components/ui/radio-group";
import { DELETED_PERSON } from "@/features/items/assignees";
import type { FieldDef_Serialize, OptionId, PersonId, Person_Serialize } from "@/lib/bindings.gen";
import type { CustomCondition } from "../ast";
import { OptionRow, withStale } from "../condition-editors";
import {
  buildOp,
  EMPTY_INPUT,
  inputOf,
  OPERATOR_LABELS,
  OPERATORS,
  type Operator,
  type OperatorInput,
  operatorOf,
} from "./ops";

/** The options of a select field in display order: the live ones by rank. */
function liveOptions(def: FieldDef_Serialize): OptionId[] {
  return def.options
    .filter((option) => !option.tombstone)
    .sort((a, b) => (a.rank < b.rank ? -1 : a.rank > b.rank ? 1 : 0))
    .map((option) => option.id);
}

function Values({
  def,
  operator,
  input,
  people,
  onChange,
}: {
  def: FieldDef_Serialize;
  operator: Operator;
  input: OperatorInput;
  people: ReadonlyMap<PersonId, Person_Serialize>;
  onChange: (input: OperatorInput) => void;
}) {
  switch (operator) {
    case "text_equals":
    case "text_contains":
      return (
        <Input
          aria-label="Text"
          autoFocus
          onChange={(event) => onChange({ ...input, text: event.target.value })}
          value={input.text}
        />
      );
    case "number_equals":
    case "number_greater":
    case "number_greater_or_equal":
    case "number_less":
    case "number_less_or_equal":
      return (
        <Input
          aria-label="Number"
          autoFocus
          onChange={(event) => onChange({ ...input, number: event.target.value })}
          type="number"
          value={input.number}
        />
      );
    case "date_before":
    case "date_after":
      return (
        <Input
          aria-label="Date"
          onChange={(event) => onChange({ ...input, date: event.target.value })}
          type="date"
          value={input.date}
        />
      );
    case "date_between":
      return (
        <div className="flex gap-2">
          <Input
            aria-label="From"
            onChange={(event) => onChange({ ...input, from: event.target.value })}
            type="date"
            value={input.from}
          />
          <Input
            aria-label="To"
            onChange={(event) => onChange({ ...input, to: event.target.value })}
            type="date"
            value={input.to}
          />
        </div>
      );
    case "options":
      return (
        <CheckboxGroup
          aria-label="Options"
          onValueChange={(options) => onChange({ ...input, options: options as OptionId[] })}
          value={[...input.options]}
        >
          {withStale(liveOptions(def), input.options).map((id) => (
            <OptionRow control={<Checkbox value={id} />} key={id}>
              {def.options.find((option) => option.id === id)?.name ?? "deleted option"}
            </OptionRow>
          ))}
        </CheckboxGroup>
      );
    case "people": {
      const live = [...people.values()].filter((person) => !person.tombstone).map((p) => p.id);
      return (
        <CheckboxGroup
          aria-label="People"
          onValueChange={(chosen) => onChange({ ...input, people: chosen as PersonId[] })}
          value={[...input.people]}
        >
          {withStale(live, input.people).map((id) => {
            const person = people.get(id);
            return (
              <OptionRow control={<Checkbox value={id} />} key={id}>
                {person && !person.tombstone ? person.display_name : DELETED_PERSON}
              </OptionRow>
            );
          })}
        </CheckboxGroup>
      );
    }
    case "checked":
    case "unchecked":
    case "is_empty":
      return null;
  }
}

/**
 * Edits one condition on a custom field: an operator of the field's type, its values, and
 * "negate". `onApply` gets the finished condition once the editor holds a complete one.
 */
export function CustomConditionEditor({
  def,
  initial,
  people,
  onApply,
}: {
  def: FieldDef_Serialize;
  initial?: CustomCondition;
  people: ReadonlyMap<PersonId, Person_Serialize>;
  onApply: (condition: CustomCondition) => void;
}) {
  const operators = OPERATORS[def.field_type];
  const [operator, setOperator] = useState<Operator>(
    initial ? operatorOf(initial.op) : (operators[0] as Operator),
  );
  const [input, setInput] = useState<OperatorInput>(initial ? inputOf(initial.op) : EMPTY_INPUT);
  const [negate, setNegate] = useState(initial?.not === true);
  const op = buildOp(operator, input);

  return (
    <form
      className="flex w-64 max-w-full flex-col gap-2"
      onSubmit={(event) => {
        event.preventDefault();
        if (!op) return;
        onApply({ ...(negate ? { not: true as const } : {}), field: "custom", fieldId: def.id, op });
      }}
    >
      <p className="truncate px-2 font-medium text-muted-foreground text-xs">{def.name}</p>
      <div className="flex max-h-64 flex-col gap-3 overflow-y-auto">
        <RadioGroup
          aria-label={`${def.name} condition`}
          onValueChange={(next) => setOperator(next as Operator)}
          value={operator}
        >
          {operators.map((candidate) => (
            <OptionRow control={<Radio value={candidate} />} key={candidate}>
              {OPERATOR_LABELS[candidate]}
            </OptionRow>
          ))}
        </RadioGroup>
        <Values def={def} input={input} onChange={setInput} operator={operator} people={people} />
      </div>
      <OptionRow
        control={
          <Checkbox checked={negate} onCheckedChange={(checked) => setNegate(checked === true)} />
        }
      >
        Negate this condition
      </OptionRow>
      <Button className="text-ui sm:text-ui" disabled={!op} size="sm" type="submit">
        Apply
      </Button>
    </form>
  );
}
