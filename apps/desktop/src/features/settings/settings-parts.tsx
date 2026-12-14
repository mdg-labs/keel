import { EllipsisIcon } from "lucide-react";
import { Fragment, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { Menu, MenuPopup, MenuTrigger } from "@/components/ui/menu";
import { Skeleton } from "@/components/ui/skeleton";
import { Tooltip, TooltipPopup, TooltipTrigger } from "@/components/ui/tooltip";
import type { FieldDef_Serialize } from "@/lib/bindings.gen";
import { liveOptions, typeLabel } from "./fields/field-data";

/**
 * What a field is, as the Small muted line of a row: its type, "Required" when items need a
 * value and, with `options`, the names of its live options. Each fact is its own element.
 */
export function FieldFacts({
  field,
  options = false,
}: {
  field: FieldDef_Serialize;
  options?: boolean;
}) {
  const facts: { key: string; text: string; truncate: boolean }[] = [
    { key: "type", text: typeLabel(field.field_type), truncate: false },
  ];
  if (field.required) facts.push({ key: "required", text: "Required", truncate: false });
  if (options) {
    const names = liveOptions(field).map((option) => option.name);
    if (names.length > 0) facts.push({ key: "options", text: names.join(", "), truncate: true });
  }
  return (
    <span className="flex min-w-0 items-center gap-x-1.5">
      {facts.map((fact, index) => (
        <Fragment key={fact.key}>
          {index > 0 ? <span aria-hidden="true">·</span> : null}
          <span className={fact.truncate ? "min-w-0 truncate" : "shrink-0"}>{fact.text}</span>
        </Fragment>
      ))}
    </span>
  );
}

/**
 * Skeleton rows in the shape of a settings group, for a view that waits. Draw it inside
 * `Delayed`, so an answer that comes at once never flashes one (docs/design.md section 6.9).
 */
export function RowsSkeleton({ label, rows = 3 }: { label: string; rows?: number }) {
  return (
    <div
      aria-label={label}
      className="flex flex-col divide-y overflow-hidden rounded-card border"
      role="status"
    >
      {Array.from({ length: rows }, (_, index) => (
        <div className="flex min-h-11 items-center gap-3 px-4 py-2" key={index}>
          <div className="flex flex-1 flex-col gap-1.5">
            <Skeleton className="h-3.5 w-40" />
            <Skeleton className="h-3 w-24" />
          </div>
        </div>
      ))}
    </div>
  );
}

/**
 * A settings row (the look of `SettingsRow`) whose name is a link that covers the whole row, for a
 * row that has a control or a "…" menu as well, which `SettingsRow` cannot have next to a link.
 * `link` draws the name: it is given the classes the link needs and returns the `Link`.
 */
export function LinkRow({
  name,
  link,
  description,
  control,
  menu,
}: {
  name: string;
  link: (props: { className: string }) => ReactNode;
  description?: ReactNode;
  control?: ReactNode;
  menu?: ReactNode;
}) {
  const label = `${name} actions`;
  return (
    <li
      className="relative flex min-h-11 items-center gap-3 px-4 py-2 transition-colors hover:bg-accent"
      data-slot="settings-row"
    >
      <span className="flex min-w-0 flex-1 flex-col">
        {link({
          className:
            "w-fit max-w-full truncate font-medium text-foreground text-ui outline-hidden after:absolute after:inset-0 focus-visible:after:ring-2 focus-visible:after:ring-brand-ring focus-visible:after:ring-inset",
        })}
        {description ? <span className="text-muted-foreground text-xs">{description}</span> : null}
      </span>
      {control || menu ? (
        <div className="relative flex shrink-0 items-center gap-2" data-slot="settings-row-control">
          {control}
          {menu ? (
            <Menu>
              <Tooltip>
                <TooltipTrigger
                  render={
                    <MenuTrigger
                      render={<Button aria-label={label} size="icon-sm" variant="ghost" />}
                    />
                  }
                >
                  <EllipsisIcon />
                </TooltipTrigger>
                <TooltipPopup>{label}</TooltipPopup>
              </Tooltip>
              <MenuPopup align="end">{menu}</MenuPopup>
            </Menu>
          ) : null}
        </div>
      ) : null}
    </li>
  );
}
