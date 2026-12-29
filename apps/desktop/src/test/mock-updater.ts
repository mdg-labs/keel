import { mockWindows } from "@tauri-apps/api/mocks";
import type { DownloadEvent } from "@tauri-apps/plugin-updater";
import { resetUpdater } from "@/features/shell/updater";

type ProgressChannel = { onmessage: (event: DownloadEvent) => void };

type Internals = {
  invoke: (command: string, args?: unknown, options?: unknown) => Promise<unknown>;
};

/**
 * Stands in for the updater, process, opener and window plugins and for `app_info` and
 * `update_prepare`, in front of the mock of `installMockCore`, which it needs installed; every
 * other call goes on to that. `latest` is what a check finds (`null`: nothing newer), `calls`
 * lists what reached the plugins and the shell, in order, `fail` rejects the next call of a
 * command and `hold` keeps the calls of one unanswered until the returned function is called.
 */
export function installMockUpdater(options: { checksForUpdates?: boolean } = {}) {
  resetUpdater();
  mockWindows("main");
  const calls: string[] = [];
  const failures = new Map<string, unknown>();
  const holds = new Map<string, Promise<void>>();
  const opened: string[] = [];
  let channel: ProgressChannel | null = null;
  const mock = {
    latest: "0.2.0" as string | null,
    calls,
    opened,
    fail(command: string, error: unknown) {
      failures.set(command, error);
    },
    hold(command: string): () => void {
      let release = () => {};
      holds.set(
        command,
        new Promise<void>((resolve) => {
          release = () => {
            holds.delete(command);
            resolve();
          };
        }),
      );
      return release;
    },
    emit(event: DownloadEvent) {
      channel?.onmessage(event);
    },
  };

  const internals = (window as unknown as { __TAURI_INTERNALS__: Internals }).__TAURI_INTERNALS__;
  const core = internals.invoke;
  let resource = 0;
  internals.invoke = async (command, args, invokeOptions) => {
    if (command === "app_info") {
      return {
        name: "Keel",
        version: "0.1.0",
        checks_for_updates: options.checksForUpdates ?? true,
      };
    }
    const known =
      command.startsWith("plugin:updater|") ||
      command === "plugin:process|restart" ||
      command === "plugin:window|show" ||
      command === "plugin:opener|open_url" ||
      command === "update_prepare";
    if (!known) {
      if (command === "plugin:resources|close") return null;
      if (command === "workspace_info" && (args as { retry: boolean }).retry) calls.push("retry");
      return core(command, args, invokeOptions);
    }
    calls.push(command.replace(/^plugin:/, ""));
    if (command === "plugin:updater|download") {
      channel = (args as { onEvent: ProgressChannel }).onEvent;
    }
    await holds.get(command);
    if (failures.has(command)) {
      const error = failures.get(command);
      failures.delete(command);
      throw error;
    }
    switch (command) {
      case "plugin:updater|check":
        return mock.latest
          ? { rid: ++resource, currentVersion: "0.1.0", version: mock.latest, rawJson: {} }
          : null;
      case "plugin:updater|download":
        return ++resource;
      case "plugin:opener|open_url":
        opened.push((args as { url: string }).url);
        return null;
      default:
        return null;
    }
  };
  return mock;
}
