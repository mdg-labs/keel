import type { ReactNode } from "react";

/**
 * The body of a settings page (docs/design.md section 6.6): a title, one sentence and the page's
 * `SettingsSection`s. The route's `PageHeader` names the page in the header bar and holds its
 * heading, so the title here is plain text and the sections are the headings below it.
 */
export function SettingsPage({
  title,
  description,
  children,
}: {
  title: string;
  description: string;
  children: ReactNode;
}) {
  return (
    <div className="flex flex-col gap-8" data-slot="settings-page">
      <header className="flex flex-col">
        <p className="font-semibold text-foreground text-title">{title}</p>
        <p className="text-muted-foreground text-sm">{description}</p>
      </header>
      {children}
    </div>
  );
}
