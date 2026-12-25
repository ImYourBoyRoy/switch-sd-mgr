// ./src/views/lazyScreens.tsx
/**
 * The screens that load on demand (adapted from NXVault). My SD, the first screen, loads with the app; every other screen is its own chunk, fetched
 * the first time it is opened and warmed quietly while the app is idle after start, so a click almost never waits. If a screen does take a moment
 * the placeholder shows only after 140 ms, so a screen that was already fetched never flashes one.
 */
import { lazy, Suspense, useEffect, useState } from "react";
import type { ReactNode } from "react";
import { t } from "../i18n";
import { SkeletonRows } from "../components/kit/Skeletons";
import { ScreenArrive } from "../components/kit/ScreenArrive";

const loaders = {
  homebrew: () => import("./homebrew/HomebrewView"),
  boot: () => import("./boot/BootMenuView"),
  system: () => import("./system/SystemSoftwareView"),
  games: () => import("./games/GamesWorkspace"),
  makeroom: () => import("./games/MakeRoomView"),
  cardhealth: () => import("./games/CardHealthView"),
  backups: () => import("./backups/BackupsView"),
  queue: () => import("./games/QueueView"),
  clone: () => import("./games/CloneView"),
  settings: () => import("./SettingsView"),
  help: () => import("./HelpView"),
};

export const HomebrewView = lazy(() =>
  loaders.homebrew().then((m) => ({ default: m.HomebrewView })),
);
export const BootMenuView = lazy(() =>
  loaders.boot().then((m) => ({ default: m.BootMenuView })),
);
export const SystemSoftwareView = lazy(() =>
  loaders.system().then((m) => ({ default: m.SystemSoftwareView })),
);
export const GamesWorkspace = lazy(() =>
  loaders.games().then((m) => ({ default: m.GamesWorkspace })),
);
export const MakeRoomView = lazy(() =>
  loaders.makeroom().then((m) => ({ default: m.MakeRoomView })),
);
export const CardHealthView = lazy(() =>
  loaders.cardhealth().then((m) => ({ default: m.CardHealthView })),
);
export const BackupsView = lazy(() =>
  loaders.backups().then((m) => ({ default: m.BackupsView })),
);
export const QueueView = lazy(() =>
  loaders.queue().then((m) => ({ default: m.QueueView })),
);
export const CloneView = lazy(() =>
  loaders.clone().then((m) => ({ default: m.CloneView })),
);
export const SettingsView = lazy(() =>
  loaders.settings().then((m) => ({ default: m.SettingsView })),
);
export const HelpView = lazy(() =>
  loaders.help().then((m) => ({ default: m.HelpView })),
);

const FALLBACK_DELAY_MS = 140;

/** Nothing at first; after a moment, quiet placeholder rows (a screen that arrives sooner never shows them). */
function ScreenFallback() {
  const [visible, setVisible] = useState(false);
  useEffect(() => {
    const timer = window.setTimeout(() => setVisible(true), FALLBACK_DELAY_MS);
    return () => window.clearTimeout(timer);
  }, []);
  return visible ? (
    <div className="view-loading">
      <SkeletonRows kind="plain" count={3} label={t("a11y.loading")} />
    </div>
  ) : null;
}

/**
 * The boundary of a screen. `screen` names what is on show (the tab, and the card for a card screen): the screen arrives with a short slide and its items arrive
 * one after another when this changes, and not otherwise (a refresh inside the screen never replays it). It sits inside the boundary, so a screen that is still being
 * fetched never shows an empty animated box (docs/UX.md 8.18).
 */
export function ScreenSuspense({ children, screen }: { children: ReactNode; screen: string }) {
  return (
    <Suspense fallback={<ScreenFallback />}>
      <ScreenArrive key={screen}>{children}</ScreenArrive>
    </Suspense>
  );
}

/**
 * After the app has started and the browser is idle, fetches every other screen one at a time (the chunks are then in the cache). It is skipped in
 * tests, and it changes nothing a person can see.
 */
export function useWarmScreens() {
  useEffect(() => {
    if (import.meta.env.MODE === "test") return;
    let cancelled = false;
    const queue = Object.values(loaders);
    const next = () => {
      const load = queue.shift();
      if (!load || cancelled) return;
      void load().catch(() => undefined);
      timer = window.setTimeout(next, 250);
    };
    let timer = window.setTimeout(next, 2500);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, []);
}
