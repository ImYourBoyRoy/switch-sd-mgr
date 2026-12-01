// ./src/utils/pageTitle.ts
/** One product name and one window title per screen: "My Games - Switch SD Manager". The screen name is the same word the sidebar shows. */
import { useEffect } from "react";
import { t } from "../i18n";
import type { StringKey } from "../i18n";
import type { ActiveTab } from "../app-types";

/** The name of every screen, as the sidebar says it (a test keeps this complete). */
export const TAB_LABELS: Record<ActiveTab, StringKey> = {
  mysd: "nav.mysd",
  mygames: "nav.games",
  library: "nav.library",
  addgames: "nav.add",
  updategames: "nav.update",
  makeroom: "nav.room",
  cardhealth: "nav.health",
  backups: "nav.backups",
  clone: "nav.clone",
  queue: "nav.queue",
  dashboard: "tools.dashboard",
  updates: "tools.updates",
  sources: "tools.sources",
  config: "tools.config",
  firmware: "nav.system",
  apps: "tools.apps",
  catalog: "tools.catalog",
  remote: "tools.ssh",
  utilities: "tools.utilities",
  settings: "nav.settings",
  logs: "tools.logs",
  help: "nav.help",
};

export function pageTitle(tab: ActiveTab): string {
  return t("app.title", { screen: t(TAB_LABELS[tab]), app: t("app.name") });
}

/** Keeps `document.title` in step with the screen on show (screen readers and the task bar read it). */
export function usePageTitle(tab: ActiveTab) {
  useEffect(() => {
    document.title = pageTitle(tab);
  }, [tab]);
}
