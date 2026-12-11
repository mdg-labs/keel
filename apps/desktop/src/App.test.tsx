import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { QueryResult_Serialize } from "@/lib/bindings.gen";
import { installMatchMedia } from "@/test/match-media";
import App from "./App";

afterEach(() => {
  cleanup();
  clearMocks();
  vi.unstubAllGlobals();
});

describe("App", () => {
  it("mounts the workspace screen with the theme switch and the app version", async () => {
    installMatchMedia(false);
    const audit = { created_at: 0, created_by: "p", updated_at: 0, updated_by: "p" };
    mockIPC(
      (command) => {
        switch (command) {
          case "app_info":
            return { name: "Keel", version: "0.0.0" };
          case "workspace_info":
            return {
              workspace: { id: "w", name: "My workspace", schema_version: 2, audit },
              person: {
                id: "p",
                kind: "human",
                display_name: "Me",
                email: null,
                audit,
                tombstone: null,
              },
              read_only: false,
            };
          case "core_query": {
            // The answer of `ListProjects` as the bindings type it (`QueryResult_Serialize`).
            const answer: QueryResult_Serialize = { type: "projects", value: [] };
            return answer;
          }
          default:
            throw new Error(`unexpected command ${command}`);
        }
      },
      { shouldMockEvents: true },
    );
    render(<App />);
    expect(await screen.findByRole("heading", { level: 1, name: "My workspace" })).toBeTruthy();
    expect(screen.getByRole("group", { name: "Theme" })).toBeTruthy();
    expect(await screen.findByText("Keel 0.0.0")).toBeTruthy();
    expect(await screen.findByText("No projects yet")).toBeTruthy();
  });
});
