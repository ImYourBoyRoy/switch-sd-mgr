// ./src/views/games/GamesShell.tsx
/** Wires the card screens into the app: the navigation model (what the sidebar holds, in order) and the routed views. */
import { useRememberedState } from "../../components/native";
import { oneOf } from "../../lib/nativeStorage";
import { gamesCheckRequested, subscribeGamesCheck } from "../../lib/gamesCheckRequest";
import { useEffect, useState } from "react";
import { Boxes, Copy, Cpu, Power, Gamepad2, HeartPulse, History, Hourglass, MemoryStick, PackageMinus } from "lucide-react";
import type { LucideIcon } from "lucide-react";
import type { StringKey } from "../../i18n";
import type { ActiveTab } from "../../app-types";
import { useGames } from "./GamesContext";
import type { GamesView } from "./GamesWorkspace";
import { MySdView } from "../care/MySdView";
import { Onboarding } from "./Onboarding";
import { BackupsView, BootMenuView, CardHealthView, CloneView, GamesWorkspace, HomebrewView, MakeRoomView, QueueView, ScreenSuspense, SystemSoftwareView } from "../lazyScreens";

export const GAME_TABS = ["mysd", "homebrew", "boot", "system", "games", "makeroom", "cardhealth", "backups", "clone", "queue"] as const;
export type GameTab = (typeof GAME_TABS)[number];

export function isGameTab(tab: ActiveTab): tab is GameTab {
  return (GAME_TABS as readonly string[]).includes(tab);
}

export interface NavEntry {
  id: ActiveTab;
  label: StringKey;
  icon: LucideIcon;
  /** A quiet "Preview" tag beside the label (a feature that works but is still being proven on hardware). */
  preview?: boolean;
}

/**
 * The sidebar, in order: the card home, the two things to keep current, the games, then the care of the card. Settings and Help sit at the bottom
 * (the shell adds them). There is no "Advanced": every entry is a feature a person can name.
 */
export const MAIN_NAV: NavEntry[] = [
  { id: "mysd", label: "nav.mysd", icon: MemoryStick },
  { id: "homebrew", label: "nav.homebrew", icon: Boxes },
  { id: "boot", label: "nav.boot", icon: Power },
  { id: "system", label: "nav.system", icon: Cpu },
  { id: "games", label: "nav.games", icon: Gamepad2 },
];
export const CARE_NAV: { label: StringKey; items: NavEntry[] } = {
  label: "nav.section.care",
  items: [
    { id: "makeroom", label: "nav.room", icon: PackageMinus },
    { id: "cardhealth", label: "nav.health", icon: HeartPulse },
    { id: "backups", label: "nav.backups", icon: History },
    { id: "clone", label: "nav.clone", icon: Copy, preview: true },
  ],
};
export const WORK_NAV: NavEntry = { id: "queue", label: "nav.queue", icon: Hourglass };

export function GamesRoutes({ tab, setTab }: { tab: GameTab; setTab: (tab: ActiveTab) => void }) {
  const { cards, cardsLoaded, refreshCards, card } = useGames();
  // The Games workspace keeps its tab while the person looks at another screen, and the games ticked in the folders wait for Add games.
  const [gamesView, setGamesView] = useRememberedState<GamesView>("gamesTab", "card", oneOf<GamesView>(["card", "folders"]));
  const [preselected, setPreselected] = useState<string[]>([]);
  // The command palette's "Check my games" wants the card's own games on screen (the window itself is opened by that screen).
  useEffect(() => subscribeGamesCheck(() => gamesCheckRequested() && setGamesView("card")), [setGamesView]);
  // Opens the Games workspace on a tab; `ids` (application ids) opens Add games on Choose with those games ticked.
  const openGames = (view: GamesView, ids?: string[]) => {
    if (ids) setPreselected(ids);
    setGamesView(view);
    setTab("games");
  };
  // The folders of games need no card: they are the computer's, not the card's.
  if (tab === "games") {
    return (
      <ScreenSuspense screen="games">
        <GamesWorkspace view={gamesView} setView={setGamesView} preselected={preselected} setPreselected={setPreselected} openRoom={() => setTab("makeroom")} />
      </ScreenSuspense>
    );
  }
  if (cardsLoaded && cards.length === 0) return <Onboarding onRefresh={() => refreshCards()} />;
  if (!card) return null;
  // Keyed by card so each screen starts fresh when the person picks another card.
  const key = card.id;
  return (
    <ScreenSuspense screen={tab === "clone" ? tab : `${tab}:${key}`}>
      {tab === "mysd" ? <MySdView key={key} openGames={() => openGames("card")} openLibrary={() => openGames("folders")} openHealth={() => setTab("cardhealth")} openHomebrew={() => setTab("homebrew")} openSystem={() => setTab("system")} /> : null}
      {tab === "homebrew" ? <HomebrewView key={key} openSystem={() => setTab("system")} /> : null}
      {tab === "boot" ? <BootMenuView key={key} openHomebrew={() => setTab("homebrew")} /> : null}
      {tab === "system" ? <SystemSoftwareView key={key} openHomebrew={() => setTab("homebrew")} /> : null}
      {tab === "makeroom" ? <MakeRoomView key={key} openHealth={() => setTab("cardhealth")} openGames={() => openGames("card")} /> : null}
      {tab === "cardhealth" ? <CardHealthView key={key} openAdd={(ids) => openGames("add", ids)} openGames={() => openGames("card")} /> : null}
      {tab === "backups" ? <BackupsView key={key} openGames={() => openGames("card")} /> : null}
      {tab === "queue" ? <QueueView key={key} /> : null}
      {/* Clone picks its own cards, so it keeps its choices when the card at the top changes. */}
      {tab === "clone" ? <CloneView /> : null}
    </ScreenSuspense>
  );
}
