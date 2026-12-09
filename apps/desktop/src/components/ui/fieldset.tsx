// Copied from coss ui (https://github.com/cosscom/ui) by the shadcn CLI.
// Source: cosscom/ui commit 30e2d2bc4fdfa71087dd9d14cb309323023e7fd2,
//   path apps/ui/registry/default/ui/fieldset.tsx (registry item @coss/fieldset).
// License: MIT, Copyright (c) 2025 coss.com and Origin UI; see THIRD_PARTY_NOTICES.md.
// Changes: the shadcn CLI rewrote the @/registry/default/* imports to the app aliases.

"use client";

import { Fieldset as FieldsetPrimitive } from "@base-ui/react/fieldset";
import type React from "react";
import { cn } from "@/lib/utils";

export function Fieldset({
  className,
  ...props
}: FieldsetPrimitive.Root.Props): React.ReactElement {
  return (
    <FieldsetPrimitive.Root
      className={className}
      data-slot="fieldset"
      {...props}
    />
  );
}
export function FieldsetLegend({
  className,
  ...props
}: FieldsetPrimitive.Legend.Props): React.ReactElement {
  return (
    <FieldsetPrimitive.Legend
      className={cn("font-semibold text-foreground", className)}
      data-slot="fieldset-legend"
      {...props}
    />
  );
}

export { FieldsetPrimitive };
