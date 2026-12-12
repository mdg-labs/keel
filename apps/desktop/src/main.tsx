import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { CoreProvider } from "./lib/core-provider";
import { queryClient } from "./lib/query-client";
import "./styles/globals.css";

const root = document.getElementById("root");
if (!root) {
  throw new Error("index.html has no #root element");
}

createRoot(root).render(
  <StrictMode>
    <CoreProvider client={queryClient}>
      <App />
    </CoreProvider>
  </StrictMode>,
);
