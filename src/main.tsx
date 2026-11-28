// ./src/main.tsx
/** Vite browser entrypoint that mounts the Switch SD Manager React shell. */
import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { GamesApiProvider } from "./api/gamesApi";
import { ToastProvider } from "./components/kit";
import { GamesProvider } from "./views/games/GamesContext";
import { initTheme } from "./theme";
import { installDevTauriShim } from "./api/devTauriShim";

initTheme();

// Development only: with `?mock=1` the older tool screens get demo data too (the game screens have their own mock engine).
if (import.meta.env.DEV && /[?&]mock=1\b/.test(window.location.search)) {
  installDevTauriShim();
}

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <GamesApiProvider>
      <ToastProvider>
        <GamesProvider>
          <App />
        </GamesProvider>
      </ToastProvider>
    </GamesApiProvider>
  </React.StrictMode>,
);
