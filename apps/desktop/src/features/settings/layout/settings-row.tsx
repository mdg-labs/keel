import { Link, type LinkProps } from "@tanstack/react-router";
import { ChevronRightIcon, EllipsisIcon } from "lucide-react";
import { type ReactNode, useId } from "react";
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
  /** The control at the right edge: a switch, a segmented control, a button. */
  control?: ReactNode;
  /** Items of the "…" menu at the right edge, `MenuItem`s of the coss menu. */
  menu?: ReactNode;
  /**
   * The "…" button cannot be used, as when the workspace is read-only; the row's name and link
   * stay as they are, unlike `disabled`.
   */
  menuDisabled?: boolean;
};

type Props =
  | (RowProps & { to?: undefined; params?: undefined; chevron?: undefined })
  | (RowProps & {
      /**
       * Makes the row a link to this page. A row without a control or menu is a link as a whole;
       * with one, its name is the link and covers the row, and the control and menu stay usable.
       */
      to: LinkProps["to"];
      /** The parameters of `to`, for a route that has some. */
      params?: LinkProps["params"];
      /** The "›" at the right edge; shown on a link row that has no control. */
      chevron?: boolean;
    });

const ROW = "flex min-h-11 items-center gap-3 px-4 py-2";
const NAME = "font-medium text-ui";
const LINK_NAME =
  "w-fit max-w-full truncate outline-hidden after:absolute after:inset-0 focus-visible:after:ring-2 focus-visible:after:ring-brand-ring focus-visible:after:ring-inset";

function Text({
  name,
  description,
  leading,
  disabled,
  nameLink,
  descriptionId,
}: Pick<RowProps, "name" | "description" | "leading" | "disabled"> & {
  nameLink?: ReactNode;
  descriptionId?: string;
}) {
  return (
    <>
      {leading ? (
        <span aria-hidden="true" className="flex shrink-0 items-center text-muted-foreground [&_svg:not([class*='size-'])]:size-3.5">
          {leading}
        </span>
      ) : null}
      <span className="flex min-w-0 flex-1 flex-col">
        {nameLink ?? (
          <span className={cn(NAME, disabled ? "text-muted-foreground" : "text-foreground")}>
            {name}
          </span>
        )}
        {description ? (
          <span className="text-muted-foreground text-xs" id={descriptionId}>
            {description}
          </span>
        ) : null}
      </span>
    </>
  );
}

function RowMenu({
  name,
  disabled,
  children,
}: {
  name: string;
  disabled: boolean;
  children: ReactNode;
}) {
  const label = `${name} actions`;
  return (
    <Menu>
      <Tooltip>
        <TooltipTrigger
          render={
            <MenuTrigger
              disabled={disabled}
              render={<Button aria-label={label} size="icon-sm" variant="ghost" />}
            />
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
 * control and a "…" menu on the right, at least 44 px high. Rows go in a `SettingsSection`, which
 * draws the hairlines between them.
 */
export function SettingsRow(props: Props) {
  const { name, description, leading, disabled = false, control, menu, menuDisabled = false, to } = props;
  const descriptionId = useId();
  const hasEnd = Boolean(control || menu);
  const linked = to !== undefined && !disabled;
  const chevron =
    to !== undefined && (props.chevron ?? !hasEnd) ? (
      <ChevronRightIcon aria-hidden="true" className="size-3.5 shrink-0 text-muted-foreground" />
    ) : null;
  const dataDisabled = disabled ? "" : undefined;

  if (linked && !hasEnd) {
    return (
      <li data-disabled={dataDisabled} data-slot="settings-row">
        <Link
          className={cn(
            ROW,
            "outline-hidden transition-colors hover:bg-accent focus-visible:ring-2 focus-visible:ring-brand-ring focus-visible:ring-inset",
          )}
          params={props.params}
          to={to}
        >
          <Text description={description} leading={leading} name={name} />
          {chevron}
        </Link>
      </li>
    );
  }

  const nameLink = linked ? (
    <Link
      aria-describedby={description ? descriptionId : undefined}
      className={cn(NAME, "text-foreground", LINK_NAME)}
      params={props.params}
      to={to}
    >
      {name}
    </Link>
  ) : undefined;
  return (
    <li
      className={cn(ROW, linked && "relative transition-colors hover:bg-accent")}
      data-disabled={dataDisabled}
      data-slot="settings-row"
    >
      <Text
        description={description}
        descriptionId={descriptionId}
        disabled={disabled}
        leading={leading}
        name={name}
        nameLink={nameLink}
      />
      {chevron}
      {hasEnd ? (
        <div
          className={cn("relative flex shrink-0 items-center gap-2", disabled && "opacity-64")}
          data-slot="settings-row-control"
          inert={disabled}
        >
          {control}
          {menu ? (
            <RowMenu disabled={menuDisabled} name={name}>
              {menu}
            </RowMenu>
          ) : null}
        </div>
      ) : null}
    </li>
  );
}
