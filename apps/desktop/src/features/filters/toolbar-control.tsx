import type { ComponentProps, ReactElement, ReactNode } from "react";
import { Count } from "@/components/marks";
import { Button } from "@/components/ui/button";
import { Tooltip, TooltipPopup, TooltipTrigger } from "@/components/ui/tooltip";
import { cn } from "@/lib/utils";

/** A control of the project toolbar (docs/design.md section 6.8): ghost, 28 px, UI size; the brand colour while a setting is active. */
export function ToolbarButton({
  active,
  className,
  ...props
}: ComponentProps<typeof Button> & { active?: boolean }) {
  return (
    <Button
      className={cn("text-ui sm:text-ui", active && "text-brand-text", className)}
      size="sm"
      variant="ghost"
      {...props}
    />
  );
}

/** A 14 px icon, the name of the control, and what is set on it (a count or a name) as a small muted count. */
export function ToolbarControlContent({
  icon,
  name,
  setting,
}: {
  icon: ReactElement;
  name: string;
  setting?: ReactNode;
}) {
  return (
    <>
      {icon}
      {name}
      {setting === undefined || setting === null ? null : <Count>{setting}</Count>}
    </>
  );
}

/** The tooltip of a toolbar control, which opens below it. `trigger` is the control's own trigger (a popover or a menu trigger). */
export function ToolbarTip({
  trigger,
  tip,
  children,
}: {
  trigger: ReactElement;
  tip: string;
  children: ReactNode;
}) {
  return (
    <Tooltip>
      <TooltipTrigger render={trigger}>{children}</TooltipTrigger>
      <TooltipPopup side="bottom">{tip}</TooltipPopup>
    </Tooltip>
  );
}
