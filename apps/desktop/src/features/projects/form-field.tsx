import type { ReactNode } from "react";
import { Field, FieldDescription, FieldError, FieldLabel } from "@/components/ui/field";

/**
 * A labelled input of a project dialog with the refusal of the core that is about it. The field
 * is not marked invalid: the form keeps submitting, so that a refused input can be sent again.
 */
export function FormField({
  label,
  error,
  description,
  children,
}: {
  label: string;
  error: string | undefined;
  description?: string;
  children: ReactNode;
}) {
  return (
    <Field>
      <FieldLabel>{label}</FieldLabel>
      {children}
      {description ? <FieldDescription>{description}</FieldDescription> : null}
      <FieldError match={error !== undefined}>{error}</FieldError>
    </Field>
  );
}
