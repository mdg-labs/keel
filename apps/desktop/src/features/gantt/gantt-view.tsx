import { FunnelXIcon, GanttChartIcon } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { type Condition, localToday } from "@/features/filters/ast";
import { EmptyState, ErrorState } from "@/features/shell/states";
import type { LocalDate, NodeId } from "@/lib/bindings.gen";
import type { GanttItem } from "./data";
import type { GanttScale } from "./gantt-search";
import { GanttLoading } from "./gantt-skeleton";
import { type GanttHandle, mountGantt } from "./mount";
import { useGanttItems } from "./use-gantt-items";

const NO_CONDITIONS: readonly Condition[] = [];

export type GanttViewProps = {
  projectId: NodeId;
  scale: GanttScale;
  conditions?: readonly Condition[];
  onClearFilters?: () => void;
  /** The item whose panel is open: its row is marked. */
  openItem?: string;
  onOpenItem: (id: string) => void;
  /** Counts how often "Today" was pressed; a change scrolls the timeline to today. */
  todayRequest?: number;
  /** Told whether a chart is on screen, which the toolbar's "Today" needs. */
  onChart?: (charted: boolean) => void;
  /** Told how many items are drawn, or `null` while that is not known. */
  onTotal?: (total: number | null) => void;
  /** The local calendar day that is today; the current one by default. */
  today?: LocalDate;
};

/** How many frames the focus is waited for after a panel has closed: a second or so. */
const RESTORE_FRAMES = 60;

/**
 * The DHTMLX chart for `items` (docs/design.md section 6.12): mounted once, destroyed on unmount,
 * and only told what changed afterwards, so that a refetch keeps the scroll, the selection and the
 * rows that are open. A mount that throws is the error boundary's: this component does not catch it.
 */
function GanttChart({
  items,
  scale,
  today,
  openItem,
  onOpenItem,
  todayRequest,
  onChart,
}: {
  items: readonly GanttItem[];
  scale: GanttScale;
  today: LocalDate;
  openItem: string | undefined;
  onOpenItem: (id: string) => void;
  todayRequest: number;
  onChart: ((charted: boolean) => void) | undefined;
}) {
  const root = useRef<HTMLDivElement>(null);
  const [handle, setHandle] = useState<GanttHandle | null>(null);
  // What the mount reads when it happens, and what a click calls: the latest the view was given.
  const latest = useRef({ onOpenItem, scale });
  useEffect(() => {
    latest.current = { onOpenItem, scale };
  }, [onOpenItem, scale]);

  useEffect(() => {
    const element = root.current;
    if (!element) return;
    const mounted = mountGantt(element, {
      paneWidth: element.clientWidth,
      scale: latest.current.scale,
      onOpen: (id) => latest.current.onOpenItem(id),
    });
    const observer = new ResizeObserver(() => mounted.resize(element.clientWidth));
    observer.observe(element);
    setHandle(mounted);
    return () => {
      observer.disconnect();
      mounted.destroy();
      setHandle(null);
    };
  }, []);

  useEffect(() => {
    if (!handle) return;
    onChart?.(true);
    return () => onChart?.(false);
  }, [handle, onChart]);

  useEffect(() => handle?.sync(items, today), [handle, items, today]);
  useEffect(() => handle?.setScale(scale), [handle, scale]);
  useEffect(() => handle?.select(openItem ?? null), [handle, openItem]);

  const handled = useRef(todayRequest);
  useEffect(() => {
    if (!handle || handled.current === todayRequest) return;
    handled.current = todayRequest;
    handle.scrollToToday(today);
  }, [handle, todayRequest, today]);

  // The panel gives the focus back to what had it before it opened, which is nothing when a click
  // on the row opened it, and the focus is then lost with the panel: put it on that item's row.
  const opened = useRef(openItem);
  useEffect(() => {
    const closed = opened.current;
    opened.current = openItem;
    if (!handle || closed === undefined || openItem !== undefined) return;
    let frame = 0;
    let frames = 0;
    const restore = () => {
      const active = document.activeElement;
      if (active && active !== document.body && !active.closest("[role=dialog]")) return;
      if (active === document.body && handle.focusRow(closed)) return;
      if ((frames += 1) < RESTORE_FRAMES) frame = requestAnimationFrame(restore);
    };
    frame = requestAnimationFrame(restore);
    return () => cancelAnimationFrame(frame);
  }, [handle, openItem]);

  return (
    <div
      aria-label="Timeline"
      className="keel-gantt flex min-h-0 flex-1 flex-col"
      data-slot="gantt"
      role="region"
    >
      <div className="min-h-0 flex-1" ref={root} />
    </div>
  );
}

/**
 * A project's Gantt chart (docs/design.md section 6.12): its epics, tasks and subtasks as an
 * outline with a bar for each that has a date, read-only. What a click on a row or a bar opens, the
 * filter bar's conditions and the scale are the caller's (the route keeps them in the URL). The
 * states of 6.9 stand in place of the chart: loading (after 200 ms), empty, a filter that hides
 * everything and a failed read, which is never an empty chart.
 */
export default function GanttView({
  projectId,
  scale,
  conditions = NO_CONDITIONS,
  onClearFilters = () => {},
  openItem,
  onOpenItem,
  todayRequest = 0,
  onChart,
  onTotal,
  today,
}: GanttViewProps) {
  const todayDay = today ?? localToday();
  const data = useGanttItems(projectId, conditions, todayDay);

  const count = data.state === "ready" && !data.loading ? data.items.length : null;
  useEffect(() => onTotal?.(count), [count, onTotal]);
  useEffect(() => () => onTotal?.(null), [onTotal]);

  if (data.state === "pending") return <GanttLoading />;
  if (data.state === "error") {
    return (
      <ErrorState
        error={data.error}
        onRetry={data.retry}
        size="view"
        title="The timeline could not be loaded"
      />
    );
  }
  if (data.empty === "none") {
    return (
      <EmptyState
        description="Give an item a start or a due date to see it on the timeline."
        icon={GanttChartIcon}
        title="No dated items"
      />
    );
  }
  if (data.empty === "filtered") {
    return (
      <EmptyState
        action={
          <Button onClick={onClearFilters} size="sm" variant="outline">
            Clear filters
          </Button>
        }
        icon={FunnelXIcon}
        title="Nothing matches the filter"
      />
    );
  }
  return (
    <>
      {data.stale ? (
        <div className="shrink-0 border-b px-3">
          <ErrorState
            error={data.stale.error}
            onRetry={data.stale.retry}
            title="The timeline could not be refreshed"
          />
        </div>
      ) : null}
      <GanttChart
        items={data.items}
        onChart={onChart}
        onOpenItem={onOpenItem}
        openItem={openItem}
        scale={scale}
        today={todayDay}
        todayRequest={todayRequest}
      />
    </>
  );
}
