import { Link } from "@tanstack/react-router";
import { ListPlusIcon, SlidersHorizontalIcon, UsersIcon, WorkflowIcon, type LucideIcon } from "lucide-react";

type Destination = {
  to: "/settings" | "/settings/workflows" | "/settings/fields" | "/settings/people";
  label: string;
  icon: LucideIcon;
};

const DESTINATIONS: Destination[] = [
  { to: "/settings", label: "General", icon: SlidersHorizontalIcon },
  { to: "/settings/workflows", label: "Workflows", icon: WorkflowIcon },
  { to: "/settings/fields", label: "Custom fields", icon: ListPlusIcon },
  { to: "/settings/people", label: "People", icon: UsersIcon },
];

// The sidebar's rows (components/ui/sidebar.tsx): 32 px, the current one on `--brand-subtle` with a
// 2 px `--brand` marker at its left edge. The router marks the current link with `data-status`; a
// child route (a workflow's page) keeps its section marked.
const LINK =
  "relative flex h-8 shrink-0 items-center gap-2 overflow-hidden rounded-control px-2 text-ui outline-hidden before:absolute before:inset-y-0 before:left-0 before:w-0.5 before:bg-transparent hover:bg-accent focus-visible:ring-2 focus-visible:ring-brand-ring data-[status=active]:bg-brand-subtle data-[status=active]:font-medium data-[status=active]:before:bg-brand [&>svg]:size-4 [&>svg]:shrink-0";

/** The sections of the settings: a column of 200 px beside the page, a row of links above it. */
export function SettingsNav() {
  return (
    <nav
      aria-label="Settings"
      className="flex gap-1 overflow-x-auto border-b px-8 py-2 lg:w-50 lg:shrink-0 lg:flex-col lg:overflow-visible lg:border-e lg:border-b-0 lg:px-3 lg:py-4"
      data-slot="settings-nav"
    >
      {DESTINATIONS.map(({ to, label, icon: Icon }) => (
        <Link activeOptions={{ exact: to === "/settings" }} className={LINK} key={to} to={to}>
          <Icon aria-hidden="true" />
          <span>{label}</span>
        </Link>
      ))}
    </nav>
  );
}
