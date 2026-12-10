import { Gantt, Willow, type IApi, type IColumnConfig, type ITask, type TLinkType } from "@svar-ui/react-gantt";
import "@svar-ui/react-gantt/all.css";
import { useMemo, useRef } from "react";
import { dateToDay, dayToDate, type Fixture } from "./fixture";
import { adapterState, sendChange, type Change, type ChartHandle, type LinkType } from "./harness";

// SVAR's default columns without the "add task" action column; DHTMLX gets the same three.
const columns: IColumnConfig[] = [
  { id: "text", header: "Task name", width: 183, flexgrow: 1 },
  { id: "start", header: "Start date", width: 120, align: "center" },
  { id: "duration", header: "Duration", width: 100, align: "center" },
];
const scales = [
  { unit: "month", step: 1, format: "%F %Y" },
  { unit: "day", step: 1, format: "%j" },
];

function datesOf(start: number, end: number): Partial<ITask> {
  return { start: dayToDate(start), end: dayToDate(end), duration: end - start };
}

// Turns the drop SVAR is about to apply into the change the core is asked for. SVAR moves by
// `diff` scale units (days here): both dates for a move, one date for a resize.
function requestedChange(api: IApi, ev: { id: string | number; diff?: number; task: Partial<ITask> }): Change | null {
  const id = Number(ev.id);
  const current = api.getTask(id);
  const start = dateToDay(current.start as Date);
  const end = dateToDay(current.end as Date);
  const diff = ev.diff ?? 0;
  if (!diff) return null;
  if (ev.task.start && ev.task.end) return { kind: "move", id, start: start + diff, end: end + diff };
  if (ev.task.start) return { kind: "resize-start", id, start: start + diff, end };
  if (ev.task.end) return { kind: "resize-end", id, start, end: end + diff };
  return null;
}

export default function SvarChart({ fixture, onReady }: { fixture: Fixture; onReady: (handle: ChartHandle) => void }) {
  const rootRef = useRef<HTMLDivElement>(null);
  const tasks = useMemo(
    () => fixture.tasks.map((t) => ({ id: t.id, parent: t.parent, text: t.text, type: "task", open: true, ...datesOf(t.start, t.end) })),
    [fixture],
  );
  const links = useMemo(() => fixture.links.map((l) => ({ id: l.id, source: l.source, target: l.target, type: "e2s" as TLinkType })), [fixture]);

  const init = (api: IApi) => {
    const applyTask = (id: number, start: number, end: number) =>
      api.exec("update-task", { id, task: datesOf(start, end), eventSource: "remote" });

    // The edits the spike measures (move, resize, link creation, row reorder) are vetoed here and
    // sent to the core; only the core's answer is applied. Other edits (progress drag, the task
    // editor) are not routed.
    api.intercept("update-task", (ev) => {
      if (ev.eventSource === "remote" || ev.inProgress) return true;
      const change = requestedChange(api, ev);
      if (!change) return true;
      const before = api.getTask(change.id);
      const was = { start: dateToDay(before.start as Date), end: dateToDay(before.end as Date) };
      sendChange(change, (result) => {
        if (result && result.kind !== "link") applyTask(result.id, result.start, result.end);
        else applyTask(change.id, was.start, was.end);
      });
      return false;
    });
    api.intercept("add-link", (ev) => {
      if (ev.eventSource === "remote") return true;
      const { source, target, type } = ev.link;
      if (source === undefined || target === undefined) return false;
      const change: Change = { kind: "link", id: Date.now(), source: Number(source), target: Number(target), type: (type ?? "e2s") as LinkType };
      sendChange(change, (result) => {
        if (result && result.kind === "link") {
          api.exec("add-link", { id: result.id, link: { id: result.id, source: result.source, target: result.target, type: result.type }, eventSource: "remote" });
        }
      });
      return false;
    });
    api.intercept("move-task", (ev) => {
      if (ev.eventSource === "remote" || ev.inProgress !== false) return true;
      adapterState.reorders.push({ id: Number(ev.id), target: Number(ev.target), mode: ev.mode });
      return false;
    });

    const root = rootRef.current;
    if (!root) throw new Error("SVAR root element missing at init");
    const linkTypeOf = (source: number, target: number): LinkType | null => {
      const found = (api.serialize({ data: "links" }) ?? []).find((l) => Number(l.source) === source && Number(l.target) === target);
      return found ? (found.type as LinkType) : null;
    };
    onReady({
      root,
      taskCount: () => api.serialize()?.length ?? 0,
      linkCount: () => api.serialize({ data: "links" })?.length ?? 0,
      renderedRows: () => root.querySelectorAll(".wx-table-container .wx-row").length,
      renderedBars: () => root.querySelectorAll(".wx-bar").length,
      barElement: (id) => root.querySelector<HTMLElement>(`.wx-bar[data-id="${id}"]`),
      rowElement: (id) => root.querySelector<HTMLElement>(`.wx-table-container .wx-row[data-id="${id}"]`),
      hasLink: linkTypeOf,
      linkElementCount: () => root.querySelectorAll(".wx-links .wx-line").length,
      taskDates: (id) => {
        const t = api.getTask(id);
        return { start: dateToDay(t.start as Date), end: dateToDay(t.end as Date) };
      },
      applyExternal: applyTask,
      applyExternalLink: (id, source, target, type) =>
        api.exec("add-link", { id, link: { id, source, target, type }, eventSource: "remote" }),
      scrollTop: () => api.getState().scrollTop,
      scrollTo: (top) => api.exec("scroll-chart", { top }),
      select: (id) => api.exec("select-task", { id }),
      selected: () => (api.getState()._selected ?? []).map((t) => Number(t.id)),
      setOpen: (id, open) => api.exec("open-task", { id, mode: open }),
      isOpen: (id) => !!api.getTask(id).open,
    });
  };

  return (
    <div ref={rootRef} className="chart-root">
      <Willow fonts={false}>
        <Gantt tasks={tasks} links={links} columns={columns} scales={scales} cellWidth={30} cellHeight={36} init={init} />
      </Willow>
    </div>
  );
}
