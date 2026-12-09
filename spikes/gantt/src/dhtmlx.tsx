import { Gantt, type GanttStatic, type Link, type Task } from "dhtmlx-gantt";
import "dhtmlx-gantt/codebase/dhtmlxgantt.css";
import { useEffect, useRef } from "react";
import { dateToDay, dayToDate, type Fixture } from "./fixture";
import { adapterState, sendChange, type Change, type ChartHandle, type LinkType } from "./harness";

const toDhx: Record<LinkType, string> = { e2s: "0", s2s: "1", e2e: "2", s2e: "3" };
const fromDhx: Record<string, LinkType> = { "0": "e2s", "1": "s2s", "2": "e2e", "3": "s2e" };

function configure(g: GanttStatic) {
  g.config.columns = [
    { name: "text", label: "Task name", tree: true, width: "*", min_width: 183 },
    { name: "start_date", label: "Start date", align: "center", width: 120 },
    { name: "duration", label: "Duration", align: "center", width: 100 },
  ];
  g.config.grid_width = 403;
  g.config.row_height = 36;
  g.config.bar_height = 24;
  g.config.min_column_width = 30;
  g.config.scales = [
    { unit: "month", step: 1, format: "%F %Y" },
    { unit: "day", step: 1, format: "%j" },
  ];
  g.config.order_branch = true;
}

export default function DhtmlxChart({ fixture, onReady }: { fixture: Fixture; onReady: (handle: ChartHandle) => void }) {
  const rootRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const root = rootRef.current;
    if (!root) throw new Error("DHTMLX root element missing");
    const g = Gantt.getGanttInstance();
    configure(g);
    // True while the adapter writes core answers or the fixture, so the veto hooks let them through.
    let remote = false;

    const showDates = (id: number, start: number, end: number) => {
      const t = g.getTask(id);
      t.start_date = dayToDate(start);
      t.end_date = dayToDate(end);
      t.duration = end - start;
    };
    const applyTask = (id: number, start: number, end: number) => {
      remote = true;
      showDates(id, start, end);
      g.updateTask(id);
      remote = false;
    };
    const applyLink = (id: number, source: number, target: number, type: LinkType) => {
      remote = true;
      g.addLink({ id, source, target, type: toDhx[type] });
      remote = false;
    };

    // The edits the spike measures (move, resize, link creation, row reorder) are vetoed here and
    // sent to the core; only the core's answer is applied. Other DHTMLX edits (lightbox, link
    // double-click, progress drag) are not routed; see edit-paths.mjs.
    g.attachEvent("onBeforeTaskChanged", (id: string | number, mode: string, original: Task) => {
      if (mode !== "move" && mode !== "resize") return true;
      const t = g.getTask(id);
      const start = dateToDay(t.start_date as Date);
      const end = dateToDay(t.end_date as Date);
      const was = { start: dateToDay(original.start_date as Date), end: dateToDay(original.end_date as Date) };
      if (start === was.start && end === was.end) return true;
      const kind = mode === "move" ? "move" : start !== was.start ? "resize-start" : "resize-end";
      const change: Change = { kind, id: Number(id), start, end };
      // Returning false makes DHTMLX restore the original dates and re-render the bar before this
      // event's task ends; the preview puts the dropped dates back before the frame is painted.
      if (adapterState.preview) {
        queueMicrotask(() => {
          showDates(change.id, start, end);
          g.refreshTask(change.id);
        });
      }
      sendChange(change, (result) => {
        if (result && result.kind !== "link") applyTask(result.id, result.start, result.end);
        else applyTask(change.id, was.start, was.end);
      });
      return false;
    });
    g.attachEvent("onBeforeLinkAdd", (_id: string | number, link: Link) => {
      if (remote) return true;
      const change: Change = { kind: "link", id: Date.now(), source: Number(link.source), target: Number(link.target), type: fromDhx[String(link.type)] };
      sendChange(change, (result) => {
        if (result && result.kind === "link") applyLink(result.id, result.source, result.target, result.type);
      });
      return false;
    });
    g.attachEvent("onBeforeRowDragEnd", (id: string | number, parent: string | number, index: number) => {
      adapterState.reorders.push({ id: Number(id), parent: Number(parent), index });
      return false;
    });

    g.init(root);
    remote = true;
    g.parse({
      data: fixture.tasks.map((t) => ({ id: t.id, parent: t.parent, text: t.text, open: true, start_date: dayToDate(t.start), end_date: dayToDate(t.end) })),
      links: fixture.links.map((l) => ({ id: l.id, source: l.source, target: l.target, type: toDhx.e2s })),
    });
    remote = false;

    onReady({
      root,
      taskCount: () => g.getTaskCount(),
      linkCount: () => g.getLinks().length,
      renderedRows: () => root.querySelectorAll(".gantt_grid_data .gantt_row").length,
      renderedBars: () => root.querySelectorAll(".gantt_task_line").length,
      barElement: (id) => root.querySelector<HTMLElement>(`.gantt_task_line[data-task-id="${id}"]`),
      rowElement: (id) => root.querySelector<HTMLElement>(`.gantt_grid_data .gantt_row[data-task-id="${id}"]`),
      hasLink: (source, target) => {
        const found = g.getLinks().find((l) => Number(l.source) === source && Number(l.target) === target);
        return found ? fromDhx[String(found.type)] : null;
      },
      linkElementCount: () => root.querySelectorAll(".gantt_task_link").length,
      taskDates: (id) => {
        const t = g.getTask(id);
        return { start: dateToDay(t.start_date as Date), end: dateToDay(t.end_date as Date) };
      },
      applyExternal: applyTask,
      applyExternalLink: applyLink,
      scrollTop: () => g.getScrollState().y,
      scrollTo: (top) => g.scrollTo(null as unknown as number, top),
      select: (id) => g.selectTask(id),
      selected: () => {
        const id = g.getSelectedId();
        return id === null || id === undefined ? [] : [Number(id)];
      },
      setOpen: (id, open) => (open ? g.open(id) : g.close(id)),
      isOpen: (id) => !!g.getTask(id).$open,
    });

    return () => g.destructor();
  }, [fixture, onReady]);

  return <div ref={rootRef} className="chart-root" />;
}
