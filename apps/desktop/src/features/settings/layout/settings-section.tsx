import { type ReactNode, useId } from "react";

/**
 * A group of settings (docs/design.md section 6.6): a title, a one-line description and a bordered
 * group whose `SettingsRow`s are separated by hairlines.
 */
export function SettingsSection({
  title,
  description,
  children,
}: {
  title: string;
  description?: string;
  children: ReactNode;
}) {
  const titleId = useId();
  return (
    <section aria-labelledby={titleId} className="flex flex-col gap-3" data-slot="settings-section">
      <header className="flex flex-col">
        <h2 className="font-semibold text-foreground text-title" id={titleId}>
          {title}
        </h2>
        {description ? <p className="text-muted-foreground text-sm">{description}</p> : null}
      </header>
      <ul className="m-0 flex list-none flex-col divide-y overflow-hidden rounded-card border p-0">
        {children}
      </ul>
    </section>
  );
}
