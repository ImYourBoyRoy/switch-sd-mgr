// ./src/views/games/LookOnlyNote.tsx
/**
 * The one note a screen shows when the chosen card is look only: what happened (the card is shown, not changed, with the engine's own reason when
 * there is one), what is still safe, and what to do. Every screen that would otherwise offer a button that cannot work (Games, Update my games,
 * Make room, Card health) shows this instead of leaving the person to find out from a disabled button.
 */
import { t } from "../../i18n";
import type { CardInfo } from "../../api/types";

export function LookOnlyNote({ card }: { card: CardInfo | null }) {
  if (!card || card.writable) return null;
  const what = card.reason === "main" ? t("card.protected.main") : card.reason === "rcm" ? t("card.protected.rcm") : t("games.lookOnly.what", { name: card.label });
  return (
    <div className="plan-notes look-only-note" role="note" aria-label={t("card.switcher.lookOnly")}>
      <p>
        <strong>{what}</strong> {t("games.lookOnly.safe")} {t("games.lookOnly.next")}
      </p>
    </div>
  );
}
