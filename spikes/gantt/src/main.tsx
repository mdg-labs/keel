import { useCallback, useEffect, useState, type ComponentType } from "react";
import { createRoot } from "react-dom/client";
import { makeFixture, type Fixture } from "./fixture";
import { adapterState, commandState, FrameLog, nextFrame, rounds, type ChartHandle, type CommandMode } from "./harness";
import "./theme.css";

type ChartComponent = ComponentType<{ fixture: Fixture; onReady: (handle: ChartHandle) => void }>;

const params = new URLSearchParams(location.search);
const lib = params.get("lib") === "dhtmlx" ? "dhtmlx" : "svar";
const taskCount = Number(params.get("n") ?? 1000);

interface LoadResult {
  mountStart: number;
  initDone: number;
  firstBars: number;
  interactive: number;
  mountToInteractive: number;
  navigationToInteractive: number;
  taskCount: number;
  linkCount: number;
  renderedRows: number;
  renderedBars: number;
  longTasksAfterInteractive: { start: number; duration: number }[];
}

const longTasks: PerformanceEntry[] = [];
new PerformanceObserver((list) => longTasks.push(...list.getEntries())).observe({ type: "longtask", buffered: true });

const fixtureStart = performance.now();
const fixture = makeFixture(taskCount);
const fixtureMs = performance.now() - fixtureStart;

let setMounted: (mountId: number | null) => void = () => {
  throw new Error("App not rendered yet");
};
let resolveReady: ((handle: ChartHandle) => void) | null = null;
let resolveAppRendered: () => void = () => {};
const appRendered = new Promise<void>((resolve) => (resolveAppRendered = resolve));
let mountCount = 0;
// Page time of the last mouse release, taken before any library handler runs.
let lastMouseUp = 0;
window.addEventListener("mouseup", () => (lastMouseUp = performance.now()), { capture: true });

const spike = {
  lib,
  taskCount,
  fixture,
  fixtureMs,
  chart: null as ChartHandle | null,
  mountCount: () => mountCount,
  lastMouseUp: () => lastMouseUp,
  load: null as LoadResult | null,
  rounds,
  adapterState,
  frameLog: null as FrameLog | null,

  // Mounts the chart and resolves once it is interactive: the library reports every task and link,
  // bars and grid rows are in the DOM, a frame has been produced, and a task queued after that frame
  // has run (the main thread is free to handle input).
  async mount(): Promise<LoadResult> {
    if (spike.chart) throw new Error("already mounted");
    const ready = new Promise<ChartHandle>((resolve) => (resolveReady = resolve));
    performance.mark("mount-start");
    const mountStart = performance.now();
    setMounted(++mountCount);
    const chart = await ready;
    const initDone = performance.now();
    while (chart.renderedBars() === 0 || chart.renderedRows() === 0) {
      if (performance.now() - mountStart > 20_000) throw new Error("no bars or rows rendered within 20 s");
      await nextFrame();
    }
    const firstBars = performance.now();
    if (chart.taskCount() !== taskCount) throw new Error(`library holds ${chart.taskCount()} tasks, fixture has ${taskCount}`);
    if (chart.linkCount() !== fixture.links.length) throw new Error(`library holds ${chart.linkCount()} links, fixture has ${fixture.links.length}`);
    await nextFrame();
    await new Promise((resolve) => setTimeout(resolve, 0));
    const interactive = performance.now();
    performance.mark("interactive");
    spike.chart = chart;
    await new Promise((resolve) => setTimeout(resolve, 1000));
    spike.load = {
      mountStart,
      initDone,
      firstBars,
      interactive,
      mountToInteractive: interactive - mountStart,
      navigationToInteractive: interactive,
      taskCount: chart.taskCount(),
      linkCount: chart.linkCount(),
      renderedRows: chart.renderedRows(),
      renderedBars: chart.renderedBars(),
      longTasksAfterInteractive: longTasks
        .filter((e) => e.startTime + e.duration > interactive)
        .map((e) => ({ start: Math.round(e.startTime - interactive), duration: Math.round(e.duration) })),
    };
    return spike.load;
  },

  async unmount(): Promise<void> {
    if (!spike.chart) throw new Error("not mounted");
    setMounted(null);
    spike.chart = null;
    await nextFrame();
    await nextFrame();
  },

  setMode(mode: CommandMode) {
    commandState.mode = mode;
  },

  setDark(dark: boolean) {
    document.documentElement.classList.toggle("dark", dark);
  },

  startFrameLog(taskId: number | null) {
    if (!spike.chart) throw new Error("not mounted");
    spike.frameLog = new FrameLog(spike.chart, taskId);
  },

  stopFrameLog() {
    const log = spike.frameLog;
    if (!log) throw new Error("no frame log running");
    spike.frameLog = null;
    return log.stop();
  },
};

declare global {
  interface Window {
    spike: typeof spike;
  }
}
window.spike = spike;

const chartModule: Promise<{ default: ChartComponent }> = lib === "dhtmlx" ? import("./dhtmlx") : import("./svar");

function App({ Chart }: { Chart: ChartComponent }) {
  const [mounted, setMountedState] = useState<number | null>(null);
  setMounted = setMountedState;
  useEffect(() => resolveAppRendered(), []);
  const onReady = useCallback((handle: ChartHandle) => {
    resolveReady?.(handle);
    resolveReady = null;
  }, []);
  return (
    <div className="app">
      <header className="toolbar">
        <strong>{lib === "dhtmlx" ? "DHTMLX Gantt" : "SVAR React Gantt"}</strong>
        <span>{taskCount.toLocaleString("en")} tasks</span>
        <button type="button" onClick={() => spike.setDark(!document.documentElement.classList.contains("dark"))}>
          Toggle dark
        </button>
      </header>
      <main className="chart">{mounted !== null && <Chart key={mounted} fixture={fixture} onReady={onReady} />}</main>
    </div>
  );
}

const { default: Chart } = await chartModule;
const rootElement = document.getElementById("root");
if (!rootElement) throw new Error("#root missing");
createRoot(rootElement).render(<App Chart={Chart} />);
await appRendered;
if (params.get("mount") !== "manual") await spike.mount();
