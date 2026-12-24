// ./src/views/games/GamesWorkspace.tsx
/**
 * Games: one workspace for everything about games. The page bar holds the title, a segmented control for the two views of the same collection (On your
 * card, In your folders) and the two things you do with it as toolbar buttons (Add games, Update my games), so the sidebar has one entry and a person never
 * has to guess which of four screens holds a game. Each shows the screen it always showed; this only chooses between them and carries the games ticked in
 * the folders over to Add games.
 */
import { useEffect, useRef } from "react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { PageHeadingLevel } from "../../components/ui";
import { Button } from "../../components/kit";
import { PageBar, ViewSwitch } from "../../components/shell";
import { AddGamesView } from "./AddGamesView";
import { GameLibraryView } from "./GameLibraryView";
import { useGames } from "./GamesContext";
import { LookOnlyNote } from "./LookOnlyNote";
import { MyGamesView } from "./MyGamesView";
import { Onboarding } from "./Onboarding";
import { SysnandNote } from "./SysnandNote";
import { UpdateGamesView } from "./UpdateGamesView";

export type GamesView = "card" | "folders" | "add" | "update";

/** The views of the collection (the segmented control) and the two things you do with it (the toolbar buttons): the order a person reads them. */
export const GAMES_VIEWS: Array<{ id: GamesView; label: StringKey }> = [
  { id: "card", label: "games.view.card" },
  { id: "folders", label: "games.view.folders" },
  { id: "add", label: "games.view.add" },
  { id: "update", label: "games.view.update" },
];

const IS_TASK: Record<GamesView, boolean> = { card: false, folders: false, add: true, update: true };

export function GamesWorkspace({ view: asked, setView, preselected, setPreselected, openRoom }: { view: GamesView; setView: (view: GamesView) => void; preselected: string[]; setPreselected: (ids: string[]) => void; openRoom?: () => void }) {
  const { cards, cardsLoaded, refreshCards, card, cardGames, updateCounts } = useGames();
  // Games the app cannot change (they live in the console's own storage) have no "Update my games": the console does that.
  const views = cardGames && !cardGames.canChange ? GAMES_VIEWS.filter((v) => v.id !== "update") : GAMES_VIEWS;
  // A tab that is not offered (the person had Update my games open, then picked a card whose games the app cannot change) is never shown with no tab selected:
  // the person lands on the card's own games, where the note says why.
  const view: GamesView = views.some((v) => v.id === asked) ? asked : "card";
  useEffect(() => {
    if (view !== asked) setView(view);
  }, [view, asked, setView]);
  // A button inside a view that sends the person to another view would leave the keyboard on a button that is gone: focus moves to the new panel instead (a press in the bar keeps it).
  const panel = useRef<HTMLDivElement>(null);
  const shown = useRef(view);
  useEffect(() => {
    if (shown.current === view) return;
    shown.current = view;
    const bar = document.getElementById("games-tab-" + view)?.closest(".page-bar");
    if (!bar?.contains(document.activeElement)) panel.current?.focus({ preventScroll: true });
  }, [view]);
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
  // Opens Add games. With application ids it opens on Choose with those games ticked (the deep link); with none, or when it is used straight as a click
  // handler (the click event is not a list), it opens on Where from, as always.
  const openAdd = (ids?: unknown) => {
    setPreselected(Array.isArray(ids) ? ids.filter((id): id is string => typeof id === "string") : []);
    setView("add");
  };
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
    body = <Onboarding onRefresh={() => refreshCards()} openFolders={() => setView("folders")} />;
  } else if (card) {
    body =
      view === "card" ? (
        <>
          <LookOnlyNote card={card} />
          <MyGamesView key={key} openAdd={openAdd} openUpdates={() => setView("update")} openFolders={() => setView("folders")} />
        </>
      ) : view === "add" && cardGames && !cardGames.canInstall ? (
        <div className="view care-view">
          <SysnandNote games={cardGames} />
          <div className="button-row">
            <Button variant="primary" onClick={() => setView("card")}>
              {t("games.view.card")}
            </Button>
            <Button onClick={() => setView("folders")}>{t("games.view.folders")}</Button>
          </div>
        </div>
      ) : view === "add" ? (
        <AddGamesView key={`${key}:${preselected.join(",")}`} openGames={() => setView("card")} openRoom={openRoom} preselected={preselected} />
      ) : (
        <UpdateGamesView key={key} openCard={() => setView("card")} openLibrary={() => setView("folders")} />
      );
  }
  const choices = views.filter((v) => !IS_TASK[v.id]).map((v) => ({ id: v.id, label: t(v.label) }));
  const tasks = views.filter((v) => IS_TASK[v.id]);
  return (
    <div className="games-workspace" data-fill={(view === "card" && !withEmummc) || view === "folders" ? "true" : undefined} data-extra={withEmummc ? "true" : undefined}>
      <PageBar
        title={t("games.workspace.title")}
        context={subtitle}
        views={<ViewSwitch choices={choices} value={IS_TASK[view] ? null : view} onChange={setView} label={t("games.views")} idPrefix="games-tab" panelId="games-panel" />}
        actions={tasks.map(({ id, label }) => (
          // The task shown is a pressed button; pressing it again goes back to the games on the card.
          <Button key={id} id={`games-tab-${id}`} aria-pressed={view === id} onClick={() => setView(view === id ? "card" : id)}>
            {t(label)}
            {id === "update" && updates > 0 ? (
              <span className="count-badge" aria-label={t("nav.update.count", { count: updates })}>
                {updates}
              </span>
            ) : null}
          </Button>
        ))}
      />
      <div className="games-panel" id="games-panel" role="tabpanel" aria-labelledby={`games-tab-${view}`} tabIndex={-1} ref={panel}>
        <PageHeadingLevel.Provider value={2}>{body}</PageHeadingLevel.Provider>
      </div>
    </div>
  );
}
