import { type ReactNode, useId } from "react";

/**
 * A group of settings (docs/design.md section 6.6): a title, a one-line description and a bordered
 * group whose `SettingsRow`s are separated by hairlines. An `action` (a button) is drawn at the
 * right end of the title line.
 */
export function SettingsSection({
  title,
  description,
  action,
  children,
}: {
  title: string;
  description?: string;
  action?: ReactNode;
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
          {description ? <p className="text-muted-foreground text-sm">{description}</p> : null}
        </div>
        {action}
      </header>
      <ul className="m-0 flex list-none flex-col divide-y overflow-hidden rounded-card border p-0">
        {children}
      </ul>
    </section>
  );
}
