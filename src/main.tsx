// ./src/main.tsx
/** Vite browser entrypoint that mounts the Switch SD Manager React shell. */
import React, { Suspense, lazy } from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { createDefaultApi, GamesApiProvider, shouldUseMock } from "./api/gamesApi";
import type { GamesApi } from "./api/gamesApi";
import { ToastProvider } from "./components/kit";
import { GamesProvider } from "./views/games/GamesContext";
import { initTheme } from "./theme";
import { blockPageZoom } from "./noZoom";

initTheme();
blockPageZoom();


// The hidden loader gallery (`?mock=1&gallery=1`): every loading scene with made-up progress. Only in mock mode, and it changes nothing.
const LoaderGallery = lazy(() => import("./views/LoaderGallery"));
const showGallery = /[?&]gallery=1\b/.test(window.location.search) && shouldUseMock();

const root = ReactDOM.createRoot(document.getElementById("root") as HTMLElement);

/**
 * The installed app uses the real engine and never loads the mock. The browser preview, `?mock=1` and the gallery load the mock engine (and, in development, the
 * demo bridge for the older tool screens) on demand, so those files are not part of what an installed app carries.
 */
async function chooseApi(): Promise<GamesApi> {
  if (!shouldUseMock()) return createDefaultApi();
  // Development only: with `?mock=1` the older tool screens get demo data too (the game screens have their own mock engine).
  if (import.meta.env.DEV && /[?&]mock=1\b/.test(window.location.search)) {
    (await import("./api/devTauriShim")).installDevTauriShim();
  }
  return (await import("./api/previewApi")).createPreviewApi();
}

if (showGallery) {
  root.render(
    <React.StrictMode>
      <Suspense fallback={null}>
        <LoaderGallery />
      </Suspense>
    </React.StrictMode>,
  );
} else {
  void chooseApi().then((api) =>
    root.render(
      <React.StrictMode>
        <GamesApiProvider api={api}>
          <ToastProvider>
            <GamesProvider>
              <App />
            </GamesProvider>
          </ToastProvider>
        </GamesApiProvider>
      </React.StrictMode>,
    ),
  );
}
