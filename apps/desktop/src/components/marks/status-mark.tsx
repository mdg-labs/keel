import type { StatusCategory } from "@/lib/bindings.gen";
import { cn } from "@/lib/utils";

/**
 * A status as a 14 px ring whose fill shows its category: empty for to do, half for in progress,
 * full with a check for done. `color` is the status's own colour (user data, the one value a
 * mark takes from outside the tokens) and `label` its name, which is the mark's accessible name.
 */
export function StatusMark({
  category,
  color,
  label,
  className,
}: {
  category: StatusCategory;
  color: string;
  label: string;
  className?: string;
}) {
  return (
    <svg
      aria-label={label}
      className={cn("size-3.5 shrink-0", className)}
      data-category={category}
      data-slot="status-mark"
      fill="none"
      role="img"
      style={{ color }}
      viewBox="0 0 14 14"
    >
      {category === "done" ? (
        <>
          <circle cx="7" cy="7" data-part="fill" fill="currentColor" r="6.5" />
          <path
            className="stroke-background"
            d="M4.2 7.2 6.2 9.1 9.8 5.1"
            data-part="check"
            strokeLinecap="round"
            strokeLinejoin="round"
            strokeWidth="1.5"
          />
        </>
      ) : (
        <>
          <circle
            cx="7"
            cy="7"
            data-part="ring"
            r="5.75"
            stroke="currentColor"
            strokeWidth="1.5"
          />
          {category === "in_progress" ? (
            <path d="M7 3.5a3.5 3.5 0 0 1 0 7Z" data-part="fill" fill="currentColor" />
          ) : null}
        </>
      )}
    </svg>
  );
}
