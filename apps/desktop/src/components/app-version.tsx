import { useEffect, useState } from "react";
import { Skeleton } from "@/components/ui/skeleton";
import { type AppInfo, commands } from "@/lib/bindings.gen";

type State =
  | { status: "loading" }
  | { status: "ready"; info: AppInfo }
  | { status: "error"; reason: string };

/** The app's name and version, read from the shell through the generated `app_info` binding. */
export function AppVersion() {
  const [state, setState] = useState<State>({ status: "loading" });

  useEffect(() => {
    let mounted = true;
    commands.appInfo().then(
      (info) => {
        if (mounted) setState({ status: "ready", info });
      },
      (error: unknown) => {
        if (mounted) setState({ status: "error", reason: String(error) });
      },
    );
    return () => {
      mounted = false;
    };
  }, []);

  switch (state.status) {
    case "loading":
      return <Skeleton aria-label="Loading app version" className="my-0.5 h-4 w-24" role="status" />;
    case "error":
      return (
        <p className="text-destructive-foreground text-xs" title={state.reason}>
          Version unavailable
        </p>
      );
    case "ready":
      return (
        <p className="text-muted-foreground text-xs">
          {state.info.name} {state.info.version}
        </p>
      );
  }
}
