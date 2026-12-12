import { vi } from "vitest";

// `mockIPC` keeps Tauri's IPC globals and reads `crypto` on `window`; node has no `window`.
vi.stubGlobal("window", globalThis);
