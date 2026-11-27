// ./src/main.tsx
/** Vite browser entrypoint that mounts the Switch SD Manager React shell. */
import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { GamesApiProvider } from "./api/gamesApi";
import { ToastProvider } from "./components/kit";
import { GamesProvider } from "./views/games/GamesContext";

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
