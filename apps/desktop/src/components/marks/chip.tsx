import type * as React from "react";
import { cn } from "@/lib/utils";

const CHIP =
  "inline-flex h-5.5 shrink-0 items-center gap-1 whitespace-nowrap rounded-control border border-chip-border px-1.5 text-xs text-chip-foreground [&_svg]:size-3 [&_svg]:shrink-0 [&_svg]:text-chip-icon";

const OVERDUE = "text-overdue [&_svg]:text-overdue";

type ChipOptions = {
  /** A 12 px icon before the text; the chip's text says what it means, so the icon is hidden from assistive technology. */
  icon?: React.ReactNode;
  /** An overdue date: the text and the icon use the overdue colour. */
  overdue?: boolean;
};

function chipClass(overdue: boolean | undefined, className: string | undefined) {
  return cn(CHIP, overdue && OVERDUE, className);
}

function Content({ icon, children }: { icon: React.ReactNode; children: React.ReactNode }) {
  return (
    <>
      {icon ? (
        <span aria-hidden className="inline-flex">
          {icon}
        </span>
      ) : null}
      {children}
    </>
  );
}

/** A secondary fact on a row or card: a due date, a field value, a count. 22 px high, 12 px text. */
export function Chip({
  icon,
  overdue,
  className,
  children,
  ...props
}: ChipOptions & React.ComponentProps<"span">) {
  return (
    <span className={chipClass(overdue, className)} data-slot="chip" {...props}>
      <Content icon={icon}>{children}</Content>
    </span>
  );
}

/**
 * A chip that can be edited: the same look as a button. Its pointer target is 28 px high, which
 * the pseudo-element supplies by reaching 4 px past the padding box above and below.
 */
export function ChipButton({
  icon,
  overdue,
  className,
  children,
  type = "button",
  ...props
}: ChipOptions & React.ComponentProps<"button">) {
  return (
    <button
      className={chipClass(
        overdue,
        cn(
          "relative cursor-pointer outline-none hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring",
          "after:absolute after:inset-x-0 after:-inset-y-1 after:content-['']",
          "disabled:cursor-default disabled:hover:bg-transparent",
          className,
        ),
      )}
      data-slot="chip"
      type={type}
      {...props}
    >
      <Content icon={icon}>{children}</Content>
    </button>
  );
}
