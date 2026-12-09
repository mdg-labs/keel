import { invoke } from "@tauri-apps/api/core";

export type LinkType = "e2s" | "s2s" | "e2e" | "s2e";

export type Change =
  | { kind: "move" | "resize-start" | "resize-end"; id: number; start: number; end: number }
  | { kind: "link"; id: number; source: number; target: number; type: LinkType };

export type CommandMode = "echo" | "adjust" | "fail";

// What every library adapter exposes to the measurement driver. Everything reads the library's own
// state or the DOM it rendered; nothing here is a copy kept by the harness.
export interface ChartHandle {
  root: HTMLElement;
  taskCount(): number;
  linkCount(): number;
  renderedRows(): number;
  renderedBars(): number;
  barElement(id: number): HTMLElement | null;
  rowElement(id: number): HTMLElement | null;
  hasLink(source: number, target: number): LinkType | null;
  linkElementCount(): number;
  taskDates(id: number): { start: number; end: number };
  applyExternal(id: number, start: number, end: number): void;
  applyExternalLink(id: number, source: number, target: number, type: LinkType): void;
  scrollTop(): number;
  scrollTo(top: number): void;
  select(id: number): void;
  selected(): number[];
  setOpen(id: number, open: boolean): void;
  isOpen(id: number): boolean;
}

export interface RoundTrip {
  change: Change;
  sentAt: number;
  answeredAt?: number;
  appliedAt?: number;
  result?: Change;
  error?: string;
}

export const rounds: RoundTrip[] = [];
export const commandState: { mode: CommandMode } = { mode: "echo" };

// Sends a vetoed edit to the mock core command and hands the core's answer (or null on failure) to
// `apply`, which writes it into the chart. The answer, never the dropped value, is what the chart
// ends up showing.
export function sendChange(change: Change, apply: (result: Change | null) => void): void {
  const round: RoundTrip = { change, sentAt: performance.now() };
  rounds.push(round);
  invoke<Change>("apply_change", { change, mode: commandState.mode }).then(
    (result) => {
      round.answeredAt = performance.now();
      round.result = result;
      apply(result);
      round.appliedAt = performance.now();
    },
    (error: unknown) => {
      round.answeredAt = performance.now();
      round.error = String(error);
      apply(null);
      round.appliedAt = performance.now();
    },
  );
}

export const nextFrame = () => new Promise<number>((resolve) => requestAnimationFrame(resolve));

const channel = new MessageChannel();
const afterFrameQueue: (() => void)[] = [];
channel.port1.onmessage = () => afterFrameQueue.shift()?.();
// Runs `callback` in the first task after the current frame's rendering step.
export function afterFrame(callback: () => void): void {
  requestAnimationFrame(() => {
    afterFrameQueue.push(callback);
    channel.port2.postMessage(null);
  });
}

export interface FrameSample {
  t: number;
  phase: "raf" | "after";
  left: number | null;
  width: number | null;
  links: number;
  scrollTop: number;
}

// Logs every frame's rAF timestamp and the chart's scroll offset. With a probed task it also logs
// that task's bar box and the number of link elements, both in the rAF callback (before the frame
// is painted) and in the first task after it.
export class FrameLog {
  samples: FrameSample[] = [];
  frames: number[] = [];
  private running = true;

  constructor(
    private readonly chart: ChartHandle,
    private readonly taskId: number | null,
  ) {
    const tick = (t: number) => {
      if (!this.running) return;
      this.frames.push(t);
      this.sample("raf");
      if (this.taskId !== null) afterFrame(() => this.running && this.sample("after"));
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  }

  private sample(phase: FrameSample["phase"]) {
    if (this.taskId === null) {
      this.samples.push({ t: performance.now(), phase, left: null, width: null, links: -1, scrollTop: this.chart.scrollTop() });
      return;
    }
    const box = this.chart.barElement(this.taskId)?.getBoundingClientRect();
    this.samples.push({
      t: performance.now(),
      phase,
      left: box ? Math.round(box.left * 10) / 10 : null,
      width: box ? Math.round(box.width * 10) / 10 : null,
      links: this.chart.linkElementCount(),
      scrollTop: this.chart.scrollTop(),
    });
  }

  stop() {
    this.running = false;
    const intervals = this.frames.slice(1).map((t, i) => t - this.frames[i]);
    return { samples: this.samples, intervals };
  }
}

export interface Reorder {
  id: number;
  parent?: number;
  index?: number;
  target?: number;
  mode?: string;
}

// `preview`: after a vetoed drag, show the dropped dates until the core answers (DHTMLX only; SVAR
// keeps the dragged bar where it was dropped by itself). `reorders`: grid row moves the libraries
// reported (and that the adapters vetoed).
export const adapterState: { preview: boolean; reorders: Reorder[] } = { preview: true, reorders: [] };
