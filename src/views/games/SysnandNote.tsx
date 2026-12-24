// ./src/views/games/SysnandNote.tsx
/**
 * The note at the top of a card's games when this app cannot change them. It says it in the engine's own three parts (`facts.games.why`: what
 * happened, what is still safe, what to do), so the words are never a guess about where the games live: the console's own storage (SysNAND) or a
 * card whose games could not be placed. With no engine words (an older engine) it falls back to the SysNAND sentences, which are only used when the
 * engine says `sysnand`. It also says which keys the games were read with.
 */
import { t } from "../../i18n";
import type { CardGames } from "../../api/types";

function keysLine(games: CardGames): string | null {
  if (!games.consoleFingerprint) return null;
  const code = games.consoleFingerprint;
  if (games.keysSource === "card_file") return t("games.sysnand.keys.card", { code });
  if (games.keysSource === "workspace") return t("games.sysnand.keys.workspace", { code });
  return t("games.sysnand.keys.other", { code });
}

export function SysnandNote({ games }: { games: CardGames }) {
  const keys = games.home === "sysnand" ? keysLine(games) : null;
  const why = games.why;
  return (
    <div className="plan-notes sysnand-note" role="note" aria-label={t(games.home === "sysnand" ? "games.sysnand.title" : "games.unknown.title")}>
      {why ? (
        <p>
          <strong>{why.whatHappened}</strong> {why.stillSafe} {why.whatToDo}
        </p>
      ) : games.home === "sysnand" ? (
        <>
          <p>
            <strong>{t("games.sysnand.title")}</strong> {t("games.sysnand.body")}
          </p>
          {games.canInstall ? <p className="drawer-note">{t("games.sysnand.canDo")}</p> : null}
        </>
      ) : (
        <p>
          <strong>{t("games.unknown.title")}</strong> {t("games.unknown.body")}
        </p>
      )}
      {keys ? <p className="drawer-note">{keys}</p> : null}
    </div>
  );
}
