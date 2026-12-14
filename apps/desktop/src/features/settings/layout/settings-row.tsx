import { Link, type LinkProps } from "@tanstack/react-router";
import { ChevronRightIcon, EllipsisIcon } from "lucide-react";
import type { ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { Menu, MenuPopup, MenuTrigger } from "@/components/ui/menu";
import { Tooltip, TooltipPopup, TooltipTrigger } from "@/components/ui/tooltip";
import { cn } from "@/lib/utils";

type RowProps = {
  name: string;
  description?: ReactNode;
  /** A mark before the name: an icon of 14 px or a small mark from `components/marks`. */
  leading?: ReactNode;
  /** The row's setting cannot be changed: the control is out of reach and the name is muted. */
  disabled?: boolean;
};

type Props =
  | (RowProps & {
      /** The control at the right edge: a switch, a segmented control, a button. */
      control?: ReactNode;
      /** Items of the "…" menu at the right edge, `MenuItem`s of the coss menu. */
      menu?: ReactNode;
      to?: undefined;
    })
  | (RowProps & {
      /** Makes the whole row a link to this page; such a row has no control or menu. */
      to: LinkProps["to"];
      control?: never;
      menu?: never;
    });

const ROW = "flex min-h-11 items-center gap-3 px-4 py-2";

function Text({ name, description, leading, disabled }: RowProps) {
  return (
    <>
      {leading ? (
        <span aria-hidden="true" className="flex shrink-0 items-center text-muted-foreground [&_svg:not([class*='size-'])]:size-3.5">
          {leading}
        </span>
      ) : null}
      <span className="flex min-w-0 flex-1 flex-col">
        <span
          className={cn("font-medium text-ui", disabled ? "text-muted-foreground" : "text-foreground")}
        >
          {name}
        </span>
        {description ? (
          <span className="text-muted-foreground text-xs">{description}</span>
        ) : null}
      </span>
    </>
  );
}

function RowMenu({ name, children }: { name: string; children: ReactNode }) {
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
 * One setting (docs/design.md section 6.6): its name and a sentence about it on the left, its
 * control or a "…" menu on the right, at least 44 px high. Rows go in a `SettingsSection`, which
 * draws the hairlines between them.
 */
export function SettingsRow(props: Props) {
  const { name, description, leading, disabled = false } = props;
  const text = <Text description={description} disabled={disabled} leading={leading} name={name} />;

  if (props.to !== undefined) {
    return (
      <li data-disabled={disabled ? "" : undefined} data-slot="settings-row">
        {disabled ? (
          <div className={ROW}>
            {text}
            <ChevronRightIcon aria-hidden="true" className="size-3.5 shrink-0 text-muted-foreground" />
          </div>
        ) : (
          <Link
            className={cn(
              ROW,
              "outline-hidden transition-colors hover:bg-accent focus-visible:ring-2 focus-visible:ring-brand-ring focus-visible:ring-inset",
            )}
            to={props.to}
          >
            {text}
            <ChevronRightIcon aria-hidden="true" className="size-3.5 shrink-0 text-muted-foreground" />
          </Link>
        )}
      </li>
    );
  }

  const { control, menu } = props;
  return (
    <li className={ROW} data-disabled={disabled ? "" : undefined} data-slot="settings-row">
      {text}
      {control || menu ? (
        <div
          className={cn("flex shrink-0 items-center gap-2", disabled && "opacity-64")}
          data-slot="settings-row-control"
          inert={disabled}
        >
          {control}
          {menu ? <RowMenu name={name}>{menu}</RowMenu> : null}
        </div>
      ) : null}
    </li>
  );
}
