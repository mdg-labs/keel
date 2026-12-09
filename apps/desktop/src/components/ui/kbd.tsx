// Copied from coss ui (https://github.com/cosscom/ui) by the shadcn CLI.
// Source: cosscom/ui commit 30e2d2bc4fdfa71087dd9d14cb309323023e7fd2,
//   path apps/ui/registry/default/ui/kbd.tsx (registry item @coss/kbd).
// License: MIT, Copyright (c) 2025 coss.com and Origin UI; see THIRD_PARTY_NOTICES.md.
// Changes: the shadcn CLI rewrote the @/registry/default/* imports to the app aliases.

import type * as React from "react";
import { cn } from "@/lib/utils";

export function Kbd({
  className,
  ...props
}: React.ComponentProps<"kbd">): React.ReactElement {
  return (
    <kbd
      className={cn(
        "pointer-events-none inline-flex h-5 min-w-5 select-none items-center justify-center gap-1 rounded-[.25rem] bg-muted px-1 font-medium font-sans text-muted-foreground text-xs [&_svg:not([class*='size-'])]:size-3",
        className,
      )}
      data-slot="kbd"
      {...props}
    />
  );
}

export function KbdGroup({
  className,
  ...props
}: React.ComponentProps<"kbd">): React.ReactElement {
  return (
    <kbd
      className={cn("inline-flex items-center gap-1", className)}
      data-slot="kbd-group"
      {...props}
    />
  );
}
