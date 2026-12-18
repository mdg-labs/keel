import { Component, type ComponentType, type ReactNode, useEffect, useState } from "react";
import { ErrorState } from "@/features/shell/states";
import { GanttLoading } from "./gantt-skeleton";
import type { GanttViewProps } from "./gantt-view";

/** Catches what the chart itself throws while it mounts or draws, and says it in place of the chart. */
class GanttBoundary extends Component<
  { onRetry: () => void; children: ReactNode },
  { error: Error | null }
> {
  state: { error: Error | null } = { error: null };

  static getDerivedStateFromError(error: unknown) {
    return { error: error instanceof Error ? error : new Error(String(error)) };
  }

  render() {
    const { error } = this.state;
    if (error === null) return this.props.children;
    return <FailedTimeline error={error} onRetry={this.props.onRetry} />;
  }
}

function FailedTimeline({ error, onRetry }: { error: Error; onRetry: () => void }) {
  return (
    <ErrorState
      error={error}
      onRetry={onRetry}
      size="view"
      title="The timeline could not be loaded"
    />
  );
}

type Loader = () => Promise<{ default: ComponentType<GanttViewProps> }>;

/** The chunk of the view: the one dynamic import that keeps DHTMLX out of the chunks the page starts with. */
const loadView: Loader = () => import("./gantt-view");

/** What the chunk of one attempt came to: the view, or why there is none; nothing while it is still loading. */
type Loaded = { attempt: number; view: ComponentType<GanttViewProps> } | { attempt: number; error: Error };

/**
 * The Gantt view, loaded as a chunk of its own: DHTMLX is about 336 KB gzipped and is only needed
 * on this page. The loading state covers the chunk too, and a chunk that does not load, like a
 * chart that cannot be mounted, is an error state with "Try again", which asks for the chunk again
 * (a failed import is not kept: each attempt makes its own).
 */
export function LazyGanttView({ load = loadView, ...props }: GanttViewProps & { load?: Loader }) {
  const [attempt, setAttempt] = useState(0);
  const [loaded, setLoaded] = useState<Loaded | null>(null);
  const retry = () => setAttempt((previous) => previous + 1);

  useEffect(() => {
    let current = true;
    load().then(
      (module) => {
        if (current) setLoaded({ attempt, view: module.default });
      },
      (reason: unknown) => {
        if (current) {
          setLoaded({ attempt, error: reason instanceof Error ? reason : new Error(String(reason)) });
        }
      },
    );
    return () => {
      current = false;
    };
  }, [attempt, load]);

  if (loaded === null || loaded.attempt !== attempt) return <GanttLoading />;
  if ("error" in loaded) return <FailedTimeline error={loaded.error} onRetry={retry} />;
  const View = loaded.view;
  return (
    <GanttBoundary key={attempt} onRetry={retry}>
      <View {...props} />
    </GanttBoundary>
  );
}
