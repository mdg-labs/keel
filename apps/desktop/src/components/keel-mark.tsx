import { useId } from "react";
import { cn } from "@/lib/utils";

/**
 * The Keel mark (assets/keel-logo-transparent.svg): three bars clipped to a hull. The outer bars
 * take the text colour; the middle bar is always the logo teal (`--logo-teal`), whatever brand
 * colour the user picked. Pass `decorative` where a visible name stands next to it; on its own
 * the mark is an image named "Keel".
 */
export function KeelMark({
  size,
  decorative = false,
  className,
}: {
  size: number;
  decorative?: boolean;
  className?: string;
}) {
  const hull = `keel-hull-${useId().replace(/[^a-zA-Z0-9]/g, "")}`;
  return (
    <svg
      {...(decorative ? { "aria-hidden": true } : { "aria-label": "Keel", role: "img" })}
      className={cn("shrink-0", className)}
      data-slot="keel-mark"
      height={size}
      viewBox="8 8.65 48 48"
      width={size}
      xmlns="http://www.w3.org/2000/svg"
    >
      <defs>
        <clipPath id={hull}>
          <path d="M8 8 H56 V34 Q56 38 52.5 40.5 L34.5 53.5 Q32 55.3 29.5 53.5 L11.5 40.5 Q8 38 8 34 Z" />
        </clipPath>
      </defs>
      <g clipPath={`url(#${hull})`}>
        <rect className="fill-current" height="40" rx="3" width="11" x="12" y="18" />
        <rect className="fill-logo-teal" height="48" rx="3" width="11" x="26.5" y="11" />
        <rect className="fill-current" height="40" rx="3" width="11" x="41" y="23" />
      </g>
    </svg>
  );
}
