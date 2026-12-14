import type { ReactNode } from "react";
import { Field, FieldDescription, FieldError, FieldLabel } from "@/components/ui/field";
import { cn } from "@/lib/utils";

/**
 * A labelled control of a form with the refusal that is about it: the label in Small above a
 * Body-size control, the description under it, and the inline error in `--destructive-foreground`.
 * The field is not marked invalid: the form keeps submitting, so that a refused input can be sent
 * again; the control carries `aria-invalid` itself.
 */
export function FormField({
  label,
  error,
  description,
  children,
}: {
  label: string;
  error?: string | undefined;
  description?: string;
  children: ReactNode;
}) {
  return (
    <Field className="gap-1.5">
      <FieldLabel className="text-xs sm:text-xs/4">{label}</FieldLabel>
      {children}
      {description ? <FieldDescription>{description}</FieldDescription> : null}
      <FieldError match={error !== undefined} role="alert">
        {error}
      </FieldError>
    </Field>
  );
}

/** The label of a group of controls (a `legend`), in the same look as the label of a field. */
export const GROUP_LABEL = "font-medium text-xs";

/** An inline error about the whole form or dialog, not about one control. */
export function FormError({ children, className }: { children: ReactNode; className?: string }) {
  return (
    <p className={cn("text-destructive-foreground text-xs", className)} role="alert">
      {children}
    </p>
  );
}
