// Copied from coss ui (https://github.com/cosscom/ui) by the shadcn CLI.
// Source: cosscom/ui commit 30e2d2bc4fdfa71087dd9d14cb309323023e7fd2,
//   path apps/ui/registry/default/ui/separator.tsx (registry item @coss/separator).
// License: MIT, Copyright (c) 2025 coss.com and Origin UI; see THIRD_PARTY_NOTICES.md.
// Changes: the shadcn CLI rewrote the @/registry/default/* imports to the app aliases.

import { Separator as SeparatorPrimitive } from "@base-ui/react/separator";
import type React from "react";
import { cn } from "@/lib/utils";

export function Separator({
  className,
  orientation = "horizontal",
  ...props
}: SeparatorPrimitive.Props): React.ReactElement {
  return (
    <SeparatorPrimitive
      className={cn(
        "shrink-0 bg-border data-[orientation=horizontal]:h-px data-[orientation=horizontal]:w-full data-[orientation=vertical]:w-px data-[orientation=vertical]:not-[[class^='h-']]:not-[[class*='_h-']]:self-stretch",
        className,
      )}
      data-slot="separator"
      orientation={orientation}
      {...props}
    />
  );
}

export { SeparatorPrimitive };
