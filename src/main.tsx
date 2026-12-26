import "./demo-guard.mjs";
import React from "react";
import ReactDOM from "react-dom/client";
import { DEMO_TOUR, IN_SHELL } from "./demo-guard.mjs";
import { loadDemo } from "./demo-data";
import "./boot.css";

async function start() {
  if (!IN_SHELL || DEMO_TOUR) await loadDemo();
  const { default: App } = await import("./App");
  ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
    <React.StrictMode>
      <App />
    </React.StrictMode>,
  );
}

void start().catch((error) => {
  document.getElementById("root")!.textContent = `Consilium could not start: ${error}`;
});
