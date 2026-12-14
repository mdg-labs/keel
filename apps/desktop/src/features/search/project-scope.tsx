import { Select, SelectItem, SelectPopup, SelectTrigger, SelectValue } from "@/components/ui/select";
import type { Node_Serialize } from "@/lib/bindings.gen";

/** The value of the choice that does not limit the search to a project. */
const ALL_PROJECTS = "all";

/**
 * The project a search is limited to, from the live projects of the workspace; `value` is the
 * project's ID, or `undefined` for every project.
 */
export function ProjectScope({
  projects,
  value,
  onChange,
}: {
  projects: readonly Node_Serialize[];
  value: string | undefined;
  onChange: (projectId: string | undefined) => void;
}) {
  const items = [
    { value: ALL_PROJECTS, label: "All projects" },
    ...projects.map((project) => ({ value: project.id, label: project.title })),
  ];
  return (
    <Select
      items={items}
      onValueChange={(next) => onChange(next === ALL_PROJECTS ? undefined : (next ?? undefined))}
      value={value ?? ALL_PROJECTS}
    >
      <SelectTrigger aria-label="Project" className="w-48 text-ui sm:text-ui" size="sm">
        <SelectValue />
      </SelectTrigger>
      <SelectPopup>
        {items.map((item) => (
          <SelectItem key={item.value} value={item.value}>
            {item.label}
          </SelectItem>
        ))}
      </SelectPopup>
    </Select>
  );
}
