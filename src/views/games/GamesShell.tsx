// ./src/views/games/GamesShell.tsx
/** Wires the card screens into the app: the navigation model (what the sidebar holds, in order) and the routed views. */
import { useState } from "react";
import type { StringKey } from "../../i18n";
import type { ActiveTab } from "../../app-types";
import { BackupsView } from "./BackupsView";
import { CardHealthView } from "./CardHealthView";
import { CloneView } from "./CloneView";
import { useGames } from "./GamesContext";
import { GamesWorkspace } from "./GamesWorkspace";
import type { GamesView } from "./GamesWorkspace";
import { HomebrewView } from "../homebrew/HomebrewView";
import { MakeRoomView } from "./MakeRoomView";
import { MySdView } from "../care/MySdView";
import { Onboarding } from "./Onboarding";
import { QueueView } from "./QueueView";
import { SystemSoftwareView } from "../system/SystemSoftwareView";

export const GAME_TABS = ["mysd", "homebrew", "system", "games", "makeroom", "cardhealth", "backups", "clone", "queue"] as const;
export type GameTab = (typeof GAME_TABS)[number];

export function isGameTab(tab: ActiveTab): tab is GameTab {
  return (GAME_TABS as readonly string[]).includes(tab);
}

export interface NavEntry {
  id: ActiveTab;
  label: StringKey;
}

/**
 * The sidebar, in order: the card home, the two things to keep current, the games, then the care of the card. Settings and Help sit at the bottom
 * (the shell adds them). There is no "Advanced": every entry is a feature a person can name.
 */
export const MAIN_NAV: NavEntry[] = [
  { id: "mysd", label: "nav.mysd" },
  { id: "homebrew", label: "nav.homebrew" },
  { id: "system", label: "nav.system" },
  { id: "games", label: "nav.games" },
];
export const CARE_NAV: { label: StringKey; items: NavEntry[] } = {
  label: "nav.section.care",
  items: [
    { id: "makeroom", label: "nav.room" },
    { id: "cardhealth", label: "nav.health" },
    { id: "backups", label: "nav.backups" },
    { id: "clone", label: "nav.clone" },
  ],
};
export const WORK_NAV: NavEntry = { id: "queue", label: "nav.queue" };

export function GamesRoutes({ tab, setTab }: { tab: GameTab; setTab: (tab: ActiveTab) => void }) {
  const { cards, cardsLoaded, refreshCards, card } = useGames();
  // The Games workspace keeps its tab while the person looks at another screen, and the games ticked in the folders wait for Add games.
  const [gamesView, setGamesView] = useState<GamesView>("card");
  const [preselected, setPreselected] = useState<string[]>([]);
  const openGames = (view: GamesView) => {
    setGamesView(view);
    setTab("games");
  };
  // The folders of games need no card: they are the computer's, not the card's.
  if (tab === "games") return <GamesWorkspace view={gamesView} setView={setGamesView} preselected={preselected} setPreselected={setPreselected} />;
  if (cardsLoaded && cards.length === 0) return <Onboarding onRefresh={() => void refreshCards()} />;
  if (!card) return null;
  // Keyed by card so each screen starts fresh when the person picks another card.
  const key = card.id;
  return (
    <>
      {tab === "mysd" ? <MySdView key={key} openGames={() => openGames("card")} openLibrary={() => openGames("folders")} openHealth={() => setTab("cardhealth")} /> : null}
      {tab === "homebrew" ? <HomebrewView key={key} openSystem={() => setTab("system")} /> : null}
      {tab === "system" ? <SystemSoftwareView key={key} openHomebrew={() => setTab("homebrew")} /> : null}
      {tab === "makeroom" ? <MakeRoomView key={key} /> : null}
      {tab === "cardhealth" ? <CardHealthView key={key} /> : null}
      {tab === "backups" ? <BackupsView key={key} openGames={() => openGames("card")} /> : null}
      {tab === "queue" ? <QueueView key={key} /> : null}
      {/* Clone picks its own cards, so it keeps its choices when the card at the top changes. */}
      {tab === "clone" ? <CloneView /> : null}
    </>
  );
}
