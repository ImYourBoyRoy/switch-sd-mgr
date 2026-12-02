// ./src/views/games/EmummcGames.tsx
/**
 * "In the emuMMC on this card": the games the card's emuMMC keeps in its own storage, in their own labelled section under the card's games. They are shown
 * only on a card whose own games live in the console's own storage (SysNAND), where the emuMMC's games would otherwise be hidden. They are read only: the
 * console does not use them unless it is started from the emuMMC entry, and this app never changes games on such a card.
 */
import { useEffect, useState } from "react";
import { t } from "../../i18n";
import { useGamesApi } from "../../api/gamesApi";
import type { EmummcGames, Game } from "../../api/types";
import { GameRow } from "../../components/kit";
import { useGames } from "./GamesContext";

export function EmummcSection({ onOpen, favourites, onToggleFavourite }: { onOpen: (game: Game) => void; favourites: ReadonlySet<string>; onToggleFavourite: (game: Game) => void }) {
  const api = useGamesApi();
  const { card, cardGames, version, namesVersion } = useGames();
  const cardId = card?.id ?? null;
  const applies = cardGames?.home === "sysnand" && cardGames.emummcUsable;
  const [view, setView] = useState<EmummcGames | null>(null);
  useEffect(() => {
    if (!cardId || !applies) {
      setView(null);
      return;
    }
    let live = true;
    api.emummcGames(cardId).then(
      (found) => live && setView(found),
      () => live && setView(null),
    );
    return () => {
      live = false;
    };
  }, [api, cardId, applies, version, namesVersion]);
  if (!view || !view.applicable) return null;
  const count = view.games.length;
  return (
    <section className="emummc-section" aria-labelledby="emummc-title">
      <header>
        <h2 id="emummc-title">{t("emummc.title")}</h2>
        <p>{t("emummc.note")}</p>
        {count > 0 || view.firmware ? <p className="drawer-note">{[count > 0 ? t("emummc.count", { count }) : null, view.firmware ? t("emummc.firmware", { version: view.firmware }) : null].filter(Boolean).join(" · ")}</p> : null}
      </header>
      {view.why ? (
        <div className="plan-notes" role="note">
          <span>{view.why.whatHappened}</span>
          <span>{view.why.stillSafe}</span>
          <span>{view.why.whatToDo}</span>
        </div>
      ) : null}
      {count === 0 && view.readable ? <p className="drawer-note">{t("emummc.empty")}</p> : null}
      {count > 0 ? (
        <div className="emummc-list game-list" role="list" aria-label={t("emummc.title")}>
          {view.games.map((game) => (
            <GameRow key={game.id} game={game} favourite={favourites.has(game.id)} onOpen={onOpen} onToggleFavourite={onToggleFavourite} />
          ))}
        </div>
      ) : null}
    </section>
  );
}
