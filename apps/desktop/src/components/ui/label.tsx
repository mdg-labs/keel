// Copied from coss ui (https://github.com/cosscom/ui) by the shadcn CLI.
// Source: cosscom/ui commit 30e2d2bc4fdfa71087dd9d14cb309323023e7fd2,
//   path apps/ui/registry/default/ui/label.tsx (registry item @coss/label).
// License: MIT, Copyright (c) 2025 coss.com and Origin UI; see THIRD_PARTY_NOTICES.md.
// Changes: the shadcn CLI rewrote the @/registry/default/* imports to the app aliases.

"use client";

import { mergeProps } from "@base-ui/react/merge-props";
import { useRender } from "@base-ui/react/use-render";
import type React from "react";
import { cn } from "@/lib/utils";

export function Label({
  className,
  render,
  ...props
}: useRender.ComponentProps<"label">): React.ReactElement {
  const defaultProps = {
    className: cn(
      "inline-flex items-center gap-2 font-medium text-base/4.5 text-foreground sm:text-sm/4",
      className,
    ),
    "data-slot": "label",
  };

  return useRender({
    defaultTagName: "label",
    props: mergeProps<"label">(defaultProps, props),
    render,
  });
}
