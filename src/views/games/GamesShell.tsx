// ./src/views/games/GamesShell.tsx
/** Wires the game-management screens into the app: nav model, card header, onboarding and the routed views. */
import { useEffect, useState } from "react";
import { RefreshCw, Usb } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import type { ActiveTab } from "../../app-types";
import { EmptyState } from "../../components/kit";
import { AddGamesView } from "./AddGamesView";
import { BackupsView } from "./BackupsView";
import { CardHealthView } from "./CardHealthView";
import { CloneView } from "./CloneView";
import { GameLibraryView } from "./GameLibraryView";
import { useGames } from "./GamesContext";
import { MakeRoomView } from "./MakeRoomView";
import { MyGamesView } from "./MyGamesView";
import { MySdView } from "../care/MySdView";
import { QueueView } from "./QueueView";
import { UpdateGamesView } from "./UpdateGamesView";

export const GAME_TABS = ["mysd", "mygames", "library", "addgames", "updategames", "makeroom", "cardhealth", "backups", "clone", "queue"] as const;
export type GameTab = (typeof GAME_TABS)[number];

export function isGameTab(tab: ActiveTab): tab is GameTab {
  return (GAME_TABS as readonly string[]).includes(tab);
}

export interface NavEntry {
  id: ActiveTab;
  label: StringKey;
}

/** The card home stays first; related game and card-care tasks read as compact workspaces. */
export const PRIMARY_NAV: NavEntry = { id: "mysd", label: "nav.mysd" };
export const GAME_NAV_GROUPS: Array<{ id: string; label: StringKey; items: NavEntry[] }> = [
  {
    id: "games",
    label: "nav.section.games",
    items: [
      { id: "mygames", label: "nav.games" },
      { id: "library", label: "nav.library" },
      { id: "addgames", label: "nav.add" },
      { id: "updategames", label: "nav.update" },
    ],
  },
  {
    id: "care",
    label: "nav.section.care",
    items: [
      { id: "makeroom", label: "nav.room" },
      { id: "cardhealth", label: "nav.health" },
      { id: "backups", label: "nav.backups" },
      { id: "clone", label: "nav.clone" },
    ],
  },
];
export const WORK_NAV: NavEntry = { id: "queue", label: "nav.queue" };

function Onboarding({ onRefresh }: { onRefresh: () => void }) {
  return (
    <div className="view view-narrow onboarding">
      <EmptyState
        icon={<Usb size={36} strokeWidth={1.5} />}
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

export function GamesRoutes({ tab, setTab }: { tab: GameTab; setTab: (tab: ActiveTab) => void }) {
  const { cards, cardsLoaded, refreshCards, card } = useGames();
  // Games chosen in the Game library travel to the Add games step; the choice is forgotten once that step is left.
  const [preselected, setPreselected] = useState<string[]>([]);
  useEffect(() => {
    if (tab !== "addgames") setPreselected([]);
  }, [tab]);
  // The Game library needs no card: the folders and the games in them are the computer's, not the card's.
  if (tab === "library") {
    return (
      <GameLibraryView
        openAdd={(ids) => {
          setPreselected(ids);
          setTab("addgames");
        }}
      />
    );
  }
  if (cardsLoaded && cards.length === 0) return <Onboarding onRefresh={() => void refreshCards()} />;
  if (!card) return null;
  // Keyed by card so each screen starts fresh when the person picks another card.
  const key = card.id;
  return (
    <>
      {tab === "mysd" ? <MySdView key={key} openGames={() => setTab("mygames")} openLibrary={() => setTab("library")} openHealth={() => setTab("cardhealth")} /> : null}
      {tab === "mygames" ? <MyGamesView key={key} openAdd={() => setTab("addgames")} /> : null}
      {tab === "addgames" ? <AddGamesView key={`${key}:${preselected.join(",")}`} openGames={() => setTab("mygames")} openLibrary={() => setTab("library")} preselected={preselected} /> : null}
      {tab === "updategames" ? <UpdateGamesView key={key} /> : null}
      {tab === "makeroom" ? <MakeRoomView key={key} /> : null}
      {tab === "cardhealth" ? <CardHealthView key={key} /> : null}
      {tab === "backups" ? <BackupsView key={key} openGames={() => setTab("mygames")} /> : null}
      {tab === "queue" ? <QueueView key={key} /> : null}
      {/* Clone picks its own cards, so it keeps its choices when the card at the top changes. */}
      {tab === "clone" ? <CloneView /> : null}
    </>
  );
}
