import { CalendarIcon } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { CheckboxGroup } from "@/components/ui/checkbox-group";
import { FieldItem } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  NumberField,
  NumberFieldDecrement,
  NumberFieldGroup,
  NumberFieldIncrement,
  NumberFieldInput,
} from "@/components/ui/number-field";
import { Select, SelectItem, SelectPopup, SelectTrigger, SelectValue } from "@/components/ui/select";
import { valueName } from "@/features/item-detail/fields/field-value";
import type { FieldDef_Serialize, PersonId, Person_Serialize } from "@/lib/bindings.gen";
import { DatePopover, formatDay, personLabel } from "./create-item-chips";
import type { FieldInput } from "./required-fields";

/** The options of a select field that can be chosen, in display order. */
function liveOptions(field: FieldDef_Serialize) {
  return field.options
    .filter((option) => !option.tombstone)
    .sort((a, b) => (a.rank < b.rank ? -1 : a.rank > b.rank ? 1 : 0));
}

/** The input for the value of one custom field, by the field's type. */
export function RequiredFieldInput({
  field,
  value,
  people,
  invalid,
  onChange,
}: {
  field: FieldDef_Serialize;
  value: FieldInput;
  people: ReadonlyMap<PersonId, Person_Serialize>;
  invalid: boolean;
  onChange: (value: FieldInput) => void;
}) {
  switch (field.field_type) {
    case "text":
    case "url":
      return (
        <Input
          aria-invalid={invalid}
          aria-label={field.name}
          onChange={(event) => onChange(event.target.value)}
          type={field.field_type === "url" ? "url" : "text"}
          value={typeof value === "string" ? value : ""}
        />
      );
    case "number":
      return (
        <NumberField
          onValueChange={(next) => onChange(next)}
          value={typeof value === "number" ? value : null}
        >
          <NumberFieldGroup>
            <NumberFieldDecrement aria-label={`Decrease ${field.name}`} />
            <NumberFieldInput aria-invalid={invalid} aria-label={field.name} />
            <NumberFieldIncrement aria-label={`Increase ${field.name}`} />
          </NumberFieldGroup>
        </NumberField>
      );
    case "date": {
      const day = typeof value === "string" && value !== "" ? value : null;
      const shown = day === null ? null : formatDay(day);
      return (
        <DatePopover
          label={field.name}
          onChange={(date) => onChange(date)}
          trigger={
            <Button
              aria-invalid={invalid || undefined}
              aria-label={valueName(field.name, shown)}
              className="w-full justify-start font-normal"
              variant="outline"
            />
          }
          value={day}
        >
          <CalendarIcon />
          {day === null ? (
            <span className="text-muted-foreground">No date</span>
          ) : (
            <time dateTime={day}>{shown}</time>
          )}
        </DatePopover>
      );
    }
    case "single_select": {
      const items = liveOptions(field).map((option) => ({ value: option.id, label: option.name }));
      return (
        <Select
          items={items}
          onValueChange={(next) => onChange(next)}
          value={typeof value === "string" ? value : null}
        >
          <SelectTrigger aria-invalid={invalid} aria-label={field.name}>
            <SelectValue placeholder="Choose an option" />
          </SelectTrigger>
          <SelectPopup>
            {items.map((item) => (
              <SelectItem key={item.value} value={item.value}>
                {item.label}
              </SelectItem>
            ))}
          </SelectPopup>
        </Select>
      );
    }
    case "multi_select":
      return (
        <CheckboxGroup
          aria-label={field.name}
          onValueChange={(next) => onChange(next)}
          value={Array.isArray(value) ? value : []}
        >
          {liveOptions(field).map((option) => (
            // Without an item of its own, each box takes the label of the field around the group.
            <FieldItem key={option.id}>
              <Label>
                <Checkbox value={option.id} />
                {option.name}
              </Label>
            </FieldItem>
          ))}
        </CheckboxGroup>
      );
    case "person": {
      const items = [...people.values()]
        .filter((person) => !person.tombstone)
        .map((person) => ({ value: person.id, label: personLabel(person) }));
      return (
        <Select
          items={items}
          onValueChange={(next) => onChange(next)}
          value={typeof value === "string" ? value : null}
        >
          <SelectTrigger aria-invalid={invalid} aria-label={field.name}>
            <SelectValue placeholder="Choose a person" />
          </SelectTrigger>
          <SelectPopup>
            {items.map((item) => (
              <SelectItem key={item.value} value={item.value}>
                {item.label}
              </SelectItem>
            ))}
          </SelectPopup>
        </Select>
      );
    }
    case "checkbox":
      return (
        <Checkbox
          aria-label={field.name}
          checked={value === true}
          onCheckedChange={(checked) => onChange(checked)}
        />
      );
  }
}
