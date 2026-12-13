import { createMemoryHistory } from "@tanstack/react-router";
import { renderWithCore } from "@/test/render-core";
import App from "@/App";
import { createAppRouter } from "@/routes/router";

/** Renders the whole app as `main.tsx` mounts it, on a memory history that starts at `path`. */
export async function renderApp(path = "/") {
  const router = createAppRouter(createMemoryHistory({ initialEntries: [path] }));
  const result = await renderWithCore(<App router={router} />);
  return { ...result, router };
}
