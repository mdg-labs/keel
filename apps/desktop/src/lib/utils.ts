// Copied from coss ui (https://github.com/cosscom/ui) by the shadcn CLI.
// Source: cosscom/ui commit 30e2d2bc4fdfa71087dd9d14cb309323023e7fd2,
//   path apps/ui/registry/default/lib/utils.ts (registry item @coss/utils).
// License: MIT, Copyright (c) 2025 coss.com and Origin UI; see THIRD_PARTY_NOTICES.md.
// Changes: `cn` merges with a tailwind-merge configuration that knows the design guide's type roles
//   (`text-meta`, `text-ui`, `text-title`, `text-item-title`) as font sizes and its radii
//   (`rounded-control`, `rounded-card`, `rounded-popup`, `rounded-lane`) as border radii.

import { type ClassValue, clsx } from "clsx";
import { extendTailwindMerge } from "tailwind-merge";

// The type roles of docs/design.md section 3, declared as `--text-*` theme entries in globals.css.
// Without them tailwind-merge reads `text-meta` as a text colour and drops it next to another one.
// The radii of section 4 are `--radius-*` theme entries too; unknown to tailwind-merge, two radius
// classes would both stay and the stylesheet order, not the later argument, would decide.
const twMerge = extendTailwindMerge({
  extend: {
    theme: {
      text: ["meta", "ui", "title", "item-title"],
      radius: ["control", "card", "popup", "lane"],
    },
  },
});

export function cn(...inputs: ClassValue[]): string {
  return twMerge(clsx(inputs));
}
