import { Outlet } from "@tanstack/react-router";
import { ReadingColumn } from "@/features/shell/reading-page";
import { SettingsNav } from "./settings-nav";

/**
 * The frame of every route under `/settings`: the navigation beside the page from a window width
 * of 1024 px, above it below that.
 */
export function SettingsLayout() {
  return (
    <div className="flex flex-1 flex-col lg:flex-row" data-slot="settings-layout">
      <SettingsNav />
      <ReadingColumn>
        <Outlet />
      </ReadingColumn>
    </div>
  );
}
