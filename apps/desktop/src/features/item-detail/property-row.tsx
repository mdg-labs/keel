import type { ComponentProps, ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { Tooltip, TooltipPopup, TooltipTrigger } from "@/components/ui/tooltip";
import { cn } from "@/lib/utils";

/** A list of property rows: in two columns where the place it is in is 512 px wide or more. */
export function PropertyList({ className, ...props }: ComponentProps<"dl">) {
  return (
    <div className="@container">
      <dl
        className={cn("grid grid-cols-1 gap-x-6 gap-y-1 @lg:grid-cols-2", className)}
        data-slot="property-list"
        {...props}
      />
    </div>
  );
}

/**
 * One property: its label (Small, muted, 96 px; a wider one wraps, within a word if need be) and
 * the slot for its value, which is a `ValueButton` (or, for a field typed in place, a
 * `GHOST_FIELD`). `error` is the core's refusal of the last edit and `hint` a muted note, both shown
 * under the value.
 */
export function PropertyRow({
  label,
  note,
  error,
  hint,
  children,
  className,
  ...props
}: {
  label: string;
  /** A second line under the label (`Required`). */
  note?: string;
  error?: string;
  hint?: string;
  children: ReactNode;
} & Omit<ComponentProps<"div">, "children">) {
  return (
    <div
      className={cn("grid grid-cols-[6rem_minmax(0,1fr)] items-start gap-2", className)}
      data-slot="property-row"
      {...props}
    >
      <dt className="wrap-anywhere flex min-h-7 min-w-0 flex-col justify-center text-muted-foreground text-xs leading-4">
        {label}
        {note ? <span>{note}</span> : null}
      </dt>
      <dd className="flex min-w-0 flex-col gap-1">
        {children}
        {hint ? <p className="text-muted-foreground text-xs">{hint}</p> : null}
        {error ? (
          <p className="text-destructive-foreground text-xs" role="alert">
            {error}
          </p>
        ) : null}
      </dd>
    </div>
  );
}

/**
 * The value of a property as a ghost button, 28 px high, that opens the property's editor. It is
 * the `render` element of the editors' triggers, and shows the value as it is read (a mark and a
 * name, a date, avatars).
 */
export function ValueButton({ className, ...props }: ComponentProps<typeof Button>) {
  return (
    <Button
      className={cn(
        "h-7 max-w-full justify-start gap-1.5 rounded-control px-2 font-normal text-ui sm:h-7 sm:text-ui",
        className,
      )}
      variant="ghost"
      {...props}
    />
  );
}

/** What an empty property reads. */
export function NoValue() {
  return <span className="text-muted-foreground">None</span>;
}

/**
 * The look of a field typed in place (the `className` of an `Input`): no border until it has the
 * focus or is marked invalid, 28 px high at the sizes the app runs at, and its text starting where
 * a `ValueButton`'s does, so it sits in a row like one. The refused look is `has-aria-invalid:`,
 * which matches `aria-invalid="true"` only; an attribute selector would also match the
 * `aria-invalid="false"` that a valid editor carries.
 */
export const GHOST_FIELD =
  "border-transparent bg-transparent text-ui shadow-none before:hidden hover:bg-accent has-focus-visible:border-ring has-focus-visible:bg-background has-aria-invalid:border-destructive/36 sm:text-ui dark:bg-transparent dark:has-focus-visible:bg-background [&_input]:ps-2 [&_input]:placeholder:text-muted-foreground";

/** An icon-only button's name, shown on hover and focus. */
export function WithTooltip({
  label,
  children,
}: {
  label: ReactNode;
  children: ComponentProps<typeof TooltipTrigger>["render"];
}) {
  return (
    <Tooltip>
      <TooltipTrigger render={children} />
      <TooltipPopup>{label}</TooltipPopup>
    </Tooltip>
  );
}

/** A property row of a loading panel: a label and a value, as grey blocks. */
export function PropertyRowSkeleton() {
  return (
    <div className="grid grid-cols-[6rem_minmax(0,1fr)] items-center gap-2">
      <Skeleton className="h-3 w-16" />
      <Skeleton className="h-7 w-28" />
    </div>
  );
}
