/**
 * The Meta type role (11 px / 16) of docs/design.md section 3. `cn` merges with tailwind-merge,
 * which reads the theme's `text-meta` as a text colour and drops it next to another one, so a
 * mark that goes through `cn` spells the size as a length.
 */
export const META_TEXT = "text-[length:var(--text-meta)] leading-4";
