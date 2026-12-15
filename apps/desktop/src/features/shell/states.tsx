import { CircleAlertIcon, type LucideIcon } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import {
  Empty,
  EmptyContent,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty";
import { Spinner } from "@/components/ui/spinner";
import type { CoreError } from "@/lib/core";
import { cn } from "@/lib/utils";

/**
 * The states a view shows besides its content (docs/design.md section 6.9). A "view" state stands
 * for the whole pane and is centred in it; a "compact" one sits in a row, a section or a dialog.
 */
type StateSize = "view" | "compact";

/** How long a skeleton waits before it is drawn: what answers sooner never flashes one. */
export const SKELETON_DELAY_MS = 200;

/**
 * The spinner line for the whole-window start (docs/design.md section 6.9), the one place a
 * spinner stands outside a button; anything that waits inside a window shows a skeleton in the
 * shape of its content inside `Delayed`, or a spinner in the button that was pressed.
 */
export function Loading({ label }: { label: string }) {
  return (
    <p className="flex items-center gap-2 text-muted-foreground text-sm">
      <Spinner aria-label={label} />
      {label}
    </p>
  );
}

/**
 * Renders its children only once `delay` has passed since it mounted, so a skeleton is not drawn
 * for an answer that is about to arrive. The wait is not an animation and applies with reduced
 * motion too.
 */
export function Delayed({
  children,
  delay = SKELETON_DELAY_MS,
}: {
  children: ReactNode;
  delay?: number;
}) {
  const [elapsed, setElapsed] = useState(false);
  useEffect(() => {
    const timer = setTimeout(() => setElapsed(true), delay);
    return () => clearTimeout(timer);
  }, [delay]);
  return elapsed ? children : null;
}

/**
 * A failed read or write: what failed, the core's message and, when the caller can ask again, a
 * retry. It replaces the content it stands for; it is never drawn as an empty state. Compact by
 * default, which suits the rows, sections and dialogs that most callers are; a whole view says
 * `size="view"`. A view may hang a `mark` above its icon (the whole-window error shows the Keel
 * mark there); it takes no room in the layout, so the error stays centred.
 */
export function ErrorState({
  title,
  error,
  onRetry,
  size = "compact",
  mark,
}: {
  title: string;
  error: Pick<CoreError, "message">;
  onRetry?: () => void;
  size?: StateSize;
  mark?: ReactNode;
}) {
  if (size === "view") {
    return (
      <div
        className="flex min-w-0 flex-1 flex-col items-center justify-center gap-4 px-6 py-12 text-center"
        data-size="view"
        data-slot="error-state"
        role="alert"
      >
        <div className="relative flex">
          {mark ? (
            <div className="absolute bottom-full left-1/2 mb-4 -translate-x-1/2">{mark}</div>
          ) : null}
          <CircleAlertIcon aria-hidden="true" className="size-5 text-destructive-foreground" />
        </div>
        <div className="flex max-w-sm flex-col gap-1">
          <p className="font-semibold text-foreground text-title">{title}</p>
          <p className="text-muted-foreground text-xs leading-4">{error.message}</p>
        </div>
        {onRetry ? (
          <Button onClick={onRetry} size="sm" variant="outline">
            Try again
          </Button>
        ) : null}
      </div>
    );
  }
  return (
    <div
      className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1.5 py-2"
      data-size="compact"
      data-slot="error-state"
      role="alert"
    >
      <CircleAlertIcon aria-hidden="true" className="size-3.5 shrink-0 text-destructive-foreground" />
      <p className="min-w-0 flex-1 basis-40 text-xs leading-4">
        <span className="font-medium text-foreground text-ui">{title}</span>{" "}
        <span className="text-muted-foreground">{error.message}</span>
      </p>
      {onRetry ? (
        <Button onClick={onRetry} size="xs" variant="outline">
          Try again
        </Button>
      ) : null}
    </div>
  );
}

/**
 * Nothing is there yet, or nothing matches: an icon, one line saying what is missing and, when
 * there is a way to add it, a line or an action that says how. The `action` is a button the
 * caller renders, so the one primary button of the view stays the caller's choice.
 */
export function EmptyState({
  icon: Icon,
  title,
  description,
  action,
  size = "view",
}: {
  icon: LucideIcon;
  title: string;
  description?: ReactNode;
  action?: ReactNode;
  size?: StateSize;
}) {
  const compact = size === "compact";
  return (
    <Empty
      className={cn(compact ? "gap-3 px-4 py-6 md:py-6" : "gap-4")}
      data-size={size}
      data-slot="empty-state"
    >
      <EmptyHeader>
        <EmptyMedia className={compact ? "mb-2" : "mb-4"} variant="icon">
          <Icon aria-hidden="true" />
        </EmptyMedia>
        <EmptyTitle className={compact ? "font-medium text-ui" : "font-semibold text-title"}>
          {title}
        </EmptyTitle>
        {description ? (
          <EmptyDescription className={compact ? "text-xs" : "text-sm"}>
            {description}
          </EmptyDescription>
        ) : null}
      </EmptyHeader>
      {action ? <EmptyContent>{action}</EmptyContent> : null}
    </Empty>
  );
}
