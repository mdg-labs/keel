import { InfoIcon, TriangleAlertIcon } from "lucide-react";
import type { ReactNode } from "react";
import { Alert } from "@/components/ui/alert";

/**
 * A notice that concerns the whole workspace (docs/design.md section 6.1): one row under the
 * header bar, full width, tinted with the colour of its meaning, with at most one `action`.
 */
export function NoticeStrip({
  children,
  action,
  variant = "warning",
}: {
  children: ReactNode;
  action?: ReactNode;
  variant?: "info" | "warning";
}) {
  const Icon = variant === "info" ? InfoIcon : TriangleAlertIcon;
  return (
    <Alert
      className="flex items-center gap-2 rounded-none border-x-0 border-t-0 px-4 py-1.5 text-ui"
      variant={variant}
    >
      <Icon aria-hidden />
      <div className="min-w-0 flex-1">{children}</div>
      {action ? <div className="shrink-0">{action}</div> : null}
    </Alert>
  );
}
