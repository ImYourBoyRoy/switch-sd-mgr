// ./src/main.tsx
/** Vite browser entrypoint that mounts the Switch SD Manager React shell. */
import React, { Suspense, lazy } from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { GamesApiProvider, shouldUseMock } from "./api/gamesApi";
import { ToastProvider } from "./components/kit";
import { GamesProvider } from "./views/games/GamesContext";
import { initTheme } from "./theme";
import { installDevTauriShim } from "./api/devTauriShim";

initTheme();

// Development only: with `?mock=1` the older tool screens get demo data too (the game screens have their own mock engine).
if (import.meta.env.DEV && /[?&]mock=1\b/.test(window.location.search)) {
  installDevTauriShim();
}

// The hidden loader gallery (`?mock=1&gallery=1`): every loading scene with made-up progress. Only in mock mode, and it changes nothing.
const LoaderGallery = lazy(() => import("./views/LoaderGallery"));
const showGallery = /[?&]gallery=1\b/.test(window.location.search) && shouldUseMock();

const root = ReactDOM.createRoot(document.getElementById("root") as HTMLElement);
if (showGallery) {
  root.render(
    <React.StrictMode>
      <Suspense fallback={null}>
        <LoaderGallery />
      </Suspense>
    </React.StrictMode>,
  );
} else {
  root.render(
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
}
