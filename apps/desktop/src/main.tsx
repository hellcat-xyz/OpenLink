import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "@fontsource-variable/geist/wght.css";
import "./styles/tokens.css";
import "./styles/base.css";
import "./components/components.css";
import { App } from "./App";
import { loadInitialState } from "./lib/app";

// Desktop app: no browser context menu or reload shortcuts in production builds.
if (import.meta.env.PROD) {
  window.addEventListener("contextmenu", (event) => {
    const target = event.target as HTMLElement | null;
    if (!target?.closest("input, textarea, .selectable")) event.preventDefault();
  });
  window.addEventListener("keydown", (event) => {
    if (event.key === "F5" || (event.ctrlKey && event.key.toLowerCase() === "r")) event.preventDefault();
  });
}

void loadInitialState();

const root = document.getElementById("root");
if (root) {
  createRoot(root).render(
    <StrictMode>
      <App />
    </StrictMode>,
  );
}
