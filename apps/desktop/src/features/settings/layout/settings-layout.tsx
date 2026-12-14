import { Outlet } from "@tanstack/react-router";
import type * as React from "react";
import { cn } from "@/lib/utils";
import { SettingsNav } from "./settings-nav";

/**
 * A page that is read, not scanned (docs/design.md section 4): 32 px of padding around a column of
 * at most 720 px.
 */
export function ReadingColumn({ className, ...props }: React.ComponentProps<"div">) {
  return (
    <div className="flex min-w-0 flex-1 flex-col p-8" data-slot="reading-page">
      <div
        className={cn("mx-auto flex w-full max-w-180 flex-1 flex-col gap-4", className)}
        data-slot="reading-column"
        {...props}
      />
    </div>
  );
}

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
