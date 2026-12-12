import type { ReactNode } from "react";
import { render } from "vitest-browser-react";
import { CoreProvider } from "@/lib/core-provider";
import { createQueryClient } from "@/lib/query-client";

/** Renders `ui` as `main.tsx` mounts the app, with a query client of its own. */
export async function renderWithCore(ui: ReactNode) {
  const client = createQueryClient();
  const result = await render(<CoreProvider client={client}>{ui}</CoreProvider>);
  return { ...result, client };
}
