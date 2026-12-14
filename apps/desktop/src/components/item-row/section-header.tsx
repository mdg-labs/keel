import { Count } from "@/components/marks";

/**
 * The header of a section of rows (the trash's "Items" and "Projects"): 28 px, the section's name
 * in UI size and weight 600 as a level 2 heading, its count right after it, a hairline below.
 * The count is left out while it is not known.
 */
export function SectionHeader({
  id,
  title,
  count,
}: {
  id: string;
  title: string;
  count?: number;
}) {
  return (
    <div className="flex h-7 shrink-0 items-center gap-1.5 border-b px-3" data-slot="section-header">
      <h2 className="font-semibold text-foreground text-ui" id={id}>
        {title}
      </h2>
      {count === undefined ? null : <Count>{count.toLocaleString()}</Count>}
    </div>
  );
}
