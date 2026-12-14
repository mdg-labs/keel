import { EllipsisIcon } from "lucide-react";
import { type ReactNode, useId } from "react";
import { Button } from "@/components/ui/button";
import { Menu, MenuPopup, MenuTrigger } from "@/components/ui/menu";
import { Skeleton } from "@/components/ui/skeleton";
import { Tooltip, TooltipPopup, TooltipTrigger } from "@/components/ui/tooltip";
import { Delayed } from "@/features/shell/states";

/**
 * The "…" menu at the right edge of a settings row, for rows that are composed here because they
 * carry more than `SettingsRow` offers (a link and a menu, inline buttons and a menu). Its trigger
 * has a tooltip and the accessible name "<name> actions", as the menu of `SettingsRow` has.
 */
export function ActionsMenu({
  name,
  children,
}: {
  name: string;
  children: ReactNode;
}) {
  const label = `${name} actions`;
  return (
    <Menu>
      <Tooltip>
        <TooltipTrigger
          render={
            <MenuTrigger render={<Button aria-label={label} size="icon-sm" variant="ghost" />} />
          }
        >
          <EllipsisIcon />
        </TooltipTrigger>
        <TooltipPopup>{label}</TooltipPopup>
      </Tooltip>
      <MenuPopup align="end">{children}</MenuPopup>
    </Menu>
  );
}

/**
 * A settings section (docs/design.md section 6.6) whose title line also carries the section's
 * action, which `SettingsSection` has no place for. The body is the caller's, a bordered group of
 * rows.
 */
export function SectionWithAction({
  title,
  description,
  action,
  children,
}: {
  title: string;
  description: string;
  action: ReactNode;
  children: ReactNode;
}) {
  const titleId = useId();
  return (
    <section aria-labelledby={titleId} className="flex flex-col gap-3" data-slot="settings-section">
      <header className="flex items-start justify-between gap-3">
        <div className="flex min-w-0 flex-col">
          <h2 className="font-semibold text-foreground text-title" id={titleId}>
            {title}
          </h2>
          <p className="text-muted-foreground text-sm">{description}</p>
        </div>
        {action}
      </header>
      {children}
    </section>
  );
}

/** The classes of the bordered group of rows, the same as `SettingsSection` draws. */
export const ROW_GROUP = "m-0 flex list-none flex-col divide-y overflow-hidden rounded-card border p-0";

const SKELETON_ROWS = ["first", "second", "third"] as const;

/**
 * Skeleton rows in the metrics of a settings row, drawn only once a wait has lasted long enough to
 * be noticed (docs/design.md section 6.9).
 */
export function LoadingRows({ label }: { label: string }) {
  return (
    <Delayed>
      <div aria-label={label} role="status">
        <ul className={ROW_GROUP}>
          {SKELETON_ROWS.map((row) => (
            <li className="flex min-h-11 items-center gap-3 px-4 py-2" key={row}>
              <Skeleton className="size-3.5 shrink-0 rounded-full" />
              <span className="flex min-w-0 flex-1 flex-col gap-1">
                <Skeleton className="h-3.5 w-40" />
                <Skeleton className="h-3 w-56" />
              </span>
            </li>
          ))}
        </ul>
      </div>
    </Delayed>
  );
}
