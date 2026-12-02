// ./src/views/games/GamesWorkspace.tsx
/**
 * Games: one workspace for everything about games. Two views of the same collection (On your card, In your folders) and the two things you do
 * with it (Add games, Update my games) sit in one row of tabs under one heading, so the sidebar has one entry and a person never has to
 * guess which of four screens holds a game. Each tab shows the screen it always showed; this only chooses between them and carries the games
 * ticked in the folders over to Add games.
 */
import { useEffect } from "react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { PageHeadingLevel } from "../../components/ui";
import { AddGamesView } from "./AddGamesView";
import { GameLibraryView } from "./GameLibraryView";
import { useGames } from "./GamesContext";
import { MyGamesView } from "./MyGamesView";
import { Onboarding } from "./Onboarding";
import { SysnandNote } from "./SysnandNote";
import { UpdateGamesView } from "./UpdateGamesView";

export type GamesView = "card" | "folders" | "add" | "update";

/** The tabs in the order a person reads them: where the games are, then what to do with them. */
export const GAMES_VIEWS: Array<{ id: GamesView; label: StringKey }> = [
  { id: "card", label: "games.view.card" },
  { id: "folders", label: "games.view.folders" },
  { id: "add", label: "games.view.add" },
  { id: "update", label: "games.view.update" },
];

function Tabs({ view, setView, updates, views }: { view: GamesView; setView: (view: GamesView) => void; updates: number; views: typeof GAMES_VIEWS }) {
  return (
    <div className="games-tabs" role="tablist" aria-label={t("games.views")}>
      {views.map(({ id, label }, index) => (
        <button
          key={id}
          type="button"
          role="tab"
          id={`games-tab-${id}`}
          aria-selected={view === id}
          aria-controls="games-panel"
          tabIndex={view === id ? 0 : -1}
          data-action={index >= 2 ? "true" : undefined}
          onClick={() => setView(id)}
          onKeyDown={(event) => {
            const step = event.key === "ArrowRight" ? 1 : event.key === "ArrowLeft" ? -1 : 0;
            if (step === 0) return;
            event.preventDefault();
            const next = views[(index + step + views.length) % views.length].id;
            setView(next);
            document.getElementById(`games-tab-${next}`)?.focus();
          }}
        >
          {t(label)}
          {id === "update" && updates > 0 ? (
            <span className="count-badge" aria-label={t("nav.update.count", { count: updates })}>
              {updates}
            </span>
          ) : null}
        </button>
      ))}
    </div>
  );
}

export function GamesWorkspace({ view, setView, preselected, setPreselected }: { view: GamesView; setView: (view: GamesView) => void; preselected: string[]; setPreselected: (ids: string[]) => void }) {
  const { cards, cardsLoaded, refreshCards, card, cardGames, updateCounts } = useGames();
  // Games the app cannot change (they live in the console's own storage) have no "Update my games": the console does that.
  const views = cardGames && !cardGames.canChange ? GAMES_VIEWS.filter((v) => v.id !== "update") : GAMES_VIEWS;
  // Games chosen in the folders travel to Add games; the choice is forgotten once that tab is left.
  useEffect(() => {
    if (view !== "add") setPreselected([]);
  }, [view, setPreselected]);
  const updates = card ? (updateCounts[card.id] ?? 0) : 0;
  // A card whose games live in the console's own storage but that also has an emuMMC shows the emuMMC's games in a section under the list: the page then
  // scrolls as a whole and the list keeps a height of its own, instead of filling the window.
  const withEmummc = view === "card" && cardGames?.home === "sysnand" && cardGames.emummcUsable;
  const subtitle = view === "folders" ? t("games.workspace.folders") : card ? t("games.workspace.card", { name: card.label }) : t("games.subtitle");
  // Keyed by card so each tab starts fresh when the person picks another card.
  const key = card?.id ?? "none";
  let body = null;
  if (view === "folders") {
    body = (
      <GameLibraryView
        openAdd={(ids) => {
          setPreselected(ids);
          setView("add");
        }}
      />
    );
  } else if (cardsLoaded && cards.length === 0) {
    body = <Onboarding onRefresh={() => void refreshCards()} />;
  } else if (card) {
    body =
      view === "card" ? (
        <MyGamesView key={key} openAdd={() => setView("add")} openUpdates={() => setView("update")} />
      ) : view === "add" && cardGames && !cardGames.canInstall ? (
        <div className="view care-view">
          <SysnandNote games={cardGames} />
        </div>
      ) : view === "add" ? (
        <AddGamesView key={`${key}:${preselected.join(",")}`} openGames={() => setView("card")} openLibrary={() => setView("folders")} preselected={preselected} />
      ) : (
        <UpdateGamesView key={key} />
      );
  }
  return (
    <div className="games-workspace" data-fill={(view === "card" && !withEmummc) || view === "folders" ? "true" : undefined} data-extra={withEmummc ? "true" : undefined}>
      <header className="games-head">
        <h1>{t("games.workspace.title")}</h1>
        <p className="subtitle">{subtitle}</p>
        <Tabs view={view} setView={setView} updates={updates} views={views} />
      </header>
      <div className="games-panel" id="games-panel" role="tabpanel" aria-labelledby={`games-tab-${view}`}>
        <PageHeadingLevel.Provider value={2}>{body}</PageHeadingLevel.Provider>
      </div>
    </div>
  );
}
