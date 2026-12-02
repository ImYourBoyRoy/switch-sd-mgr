// ./src/views/games/SysnandNote.tsx
/**
 * The one sentence at the top of a card's games when this app cannot change them: they live in the console's own storage (SysNAND), which the app cannot
 * reach from the card, so it shows them and says where changes are made. It also says what the app CAN do on such a card and which keys it read them with.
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
  return (
    <div className="plan-notes sysnand-note" role="note" aria-label={t("games.sysnand.title")}>
      {games.home === "sysnand" || !games.why ? (
        <p>
          <strong>{t("games.sysnand.title")}</strong> {t("games.sysnand.body")}
        </p>
      ) : (
        <p>
          <strong>{games.why.whatHappened}</strong> {games.why.whatToDo}
        </p>
      )}
      {games.canInstall ? <p className="drawer-note">{t("games.sysnand.canDo")}</p> : null}
      {keys ? <p className="drawer-note">{keys}</p> : null}
    </div>
  );
}
