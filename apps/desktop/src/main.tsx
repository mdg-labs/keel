import { createHashHistory } from "@tanstack/react-router";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { CoreProvider } from "./lib/core-provider";
import { queryClient } from "./lib/query-client";
import { createAppRouter } from "./routes/router";
import "./styles/globals.css";

const root = document.getElementById("root");
if (!root) {
  throw new Error("index.html has no #root element");
}

// The webview serves one document, so routes live in the hash and a reload keeps its place.
const router = createAppRouter(createHashHistory());

createRoot(root).render(
  <StrictMode>
    <CoreProvider client={queryClient}>
      <App router={router} />
    </CoreProvider>
  </StrictMode>,
);
