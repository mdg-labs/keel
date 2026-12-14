// Copied from coss ui (https://github.com/cosscom/ui) by the shadcn CLI.
// Source: cosscom/ui commit 30e2d2bc4fdfa71087dd9d14cb309323023e7fd2,
//   path apps/ui/registry/default/lib/utils.ts (registry item @coss/utils).
// License: MIT, Copyright (c) 2025 coss.com and Origin UI; see THIRD_PARTY_NOTICES.md.
// Changes: `cn` merges with a tailwind-merge configuration that knows the design guide's type roles
//   (`text-meta`, `text-ui`, `text-title`, `text-item-title`) as font sizes.

import { type ClassValue, clsx } from "clsx";
import { extendTailwindMerge } from "tailwind-merge";

// The type roles of docs/design.md section 3, declared as `--text-*` theme entries in globals.css.
// Without them tailwind-merge reads `text-meta` as a text colour and drops it next to another one.
const twMerge = extendTailwindMerge({
  extend: {
    theme: {
      text: ["meta", "ui", "title", "item-title"],
    },
  },
});

export function cn(...inputs: ClassValue[]): string {
  return twMerge(clsx(inputs));
}
