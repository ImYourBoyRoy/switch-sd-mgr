// ./src/views/games/GamesShell.tsx
/** Wires the game-management screens into the app: nav model, card header, onboarding and the routed views. */
import { Gamepad2, HeartPulse, History, ListChecks, PlusCircle, RefreshCw, Sparkles, Usb } from "lucide-react";
import type { ComponentType } from "react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import type { ActiveTab } from "../../app-types";
import { EmptyState } from "../../components/kit";
import { AddGamesView } from "./AddGamesView";
import { BackupsView } from "./BackupsView";
import { CardHealthView } from "./CardHealthView";
import { CardSwitcher } from "./CardSwitcher";
import { useGames } from "./GamesContext";
import { MakeRoomView } from "./MakeRoomView";
import { MyGamesView } from "./MyGamesView";
import { QueueView } from "./QueueView";
import { UpdateGamesView } from "./UpdateGamesView";

export const GAME_TABS = ["mygames", "addgames", "updategames", "makeroom", "cardhealth", "backups", "queue"] as const;
export type GameTab = (typeof GAME_TABS)[number];

export function isGameTab(tab: ActiveTab): tab is GameTab {
  return (GAME_TABS as readonly string[]).includes(tab);
}

export interface NavEntry {
  id: ActiveTab;
  label: StringKey;
  icon: ComponentType<{ size?: number }>;
}

/** The friendly front door: what a person actually wants to do. */
export const GAME_NAV: NavEntry[] = [
  { id: "mygames", label: "nav.games", icon: Gamepad2 },
  { id: "addgames", label: "nav.add", icon: PlusCircle },
  { id: "updategames", label: "nav.update", icon: RefreshCw },
  { id: "makeroom", label: "nav.room", icon: Sparkles },
  { id: "cardhealth", label: "nav.health", icon: HeartPulse },
  { id: "backups", label: "nav.backups", icon: History },
  { id: "queue", label: "nav.queue", icon: ListChecks },
];

function Onboarding({ onRefresh }: { onRefresh: () => void }) {
  return (
    <div className="view onboarding">
      <EmptyState
        icon={<Usb size={44} />}
        title={t("onboarding.title")}
        body={t("onboarding.body")}
        action={
          <div className="onboarding-steps">
            <ol>
              <li>{t("onboarding.step1")}</li>
              <li>{t("onboarding.step2")}</li>
              <li>{t("onboarding.step3")}</li>
            </ol>
            <p className="drawer-note">{t("onboarding.safe")}</p>
            <button type="button" className="btn-primary" onClick={onRefresh}>
              <RefreshCw size={16} aria-hidden="true" /> {t("onboarding.refresh")}
            </button>
          </div>
        }
      />
    </div>
  );
}

export function GamesCardHeader() {
  return (
    <div className="games-card-header">
      <CardSwitcher />
    </div>
  );
}

export function GamesRoutes({ tab, setTab }: { tab: GameTab; setTab: (tab: ActiveTab) => void }) {
  const { cards, cardsLoaded, refreshCards, card } = useGames();
  if (cardsLoaded && cards.length === 0) return <Onboarding onRefresh={() => void refreshCards()} />;
  if (!card) return null;
  // Keyed by card so each screen starts fresh when the person picks another card.
  const key = card.id;
  return (
    <>
      {tab === "mygames" ? <MyGamesView key={key} openAdd={() => setTab("addgames")} /> : null}
      {tab === "addgames" ? <AddGamesView key={key} openGames={() => setTab("mygames")} /> : null}
      {tab === "updategames" ? <UpdateGamesView key={key} /> : null}
      {tab === "makeroom" ? <MakeRoomView key={key} /> : null}
      {tab === "cardhealth" ? <CardHealthView key={key} /> : null}
      {tab === "backups" ? <BackupsView key={key} openGames={() => setTab("mygames")} /> : null}
      {tab === "queue" ? <QueueView key={key} /> : null}
    </>
  );
}
