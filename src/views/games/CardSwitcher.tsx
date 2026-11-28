// ./src/views/games/CardSwitcher.tsx
/** Header strip showing connected cards. The main card is always shown as look-only. */
import { CircleAlert, CircleCheck, CircleHelp, Eye, HardDrive, RefreshCw, Usb } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { formatBytes } from "../../api/format";
import type { CardInfo, Health } from "../../api/types";
import { useGames } from "./GamesContext";

function HealthDot({ health }: { health: Health }) {
  const label = t(`card.health.${health}` as StringKey);
  const Icon = health === "ok" ? CircleCheck : health === "unknown" ? CircleHelp : CircleAlert;
  const colour = health === "ok" ? "var(--good)" : health === "attention" ? "var(--attention)" : health === "problem" ? "var(--problem)" : "var(--muted)";
  return <Icon size={16} aria-label={label} role="img" style={{ color: colour }} />;
}

export function cardReasonText(card: CardInfo): string | null {
  if (card.writable) return null;
  if (card.reason === "main") return t("card.protected.main");
  if (card.reason === "rcm") return t("card.protected.rcm");
  return t("card.switcher.lookOnly");
}

export function CardSwitcher() {
  const { cards, card, selectCard, refreshCards } = useGames();
  if (cards.length === 0) {
    return (
      <div className="card-strip" aria-label={t("card.switcher.label")}>
        <span className="card-strip-empty">{t("card.switcher.none")}</span>
        <button type="button" className="btn-ghost" onClick={() => void refreshCards()} aria-label={t("onboarding.refresh")}>
          <RefreshCw size={16} aria-hidden="true" />
        </button>
      </div>
    );
  }
  return (
    <div className="card-strip">
      <div role="radiogroup" aria-label={t("card.switcher.label")} className="card-strip-list">
        {cards.map((c) => {
          const selected = card?.id === c.id;
          const reason = cardReasonText(c);
          return (
            <button
              key={c.id}
              type="button"
              role="radio"
              aria-checked={selected}
              className="card-chip"
              data-selected={selected}
              title={reason ?? undefined}
              aria-label={t("a11y.cardStatus", { label: c.label, role: t(`card.role.${c.role}` as StringKey), health: t(`card.health.${c.health}` as StringKey) })}
              onClick={() => selectCard(c.id)}
            >
              {c.role === "rcm_loader" ? <Usb size={18} aria-hidden="true" /> : <HardDrive size={18} aria-hidden="true" />}
              <span className="card-chip-text">
                <strong>{t(`card.role.${c.role}` as StringKey)}</strong>
                <small>
                  {c.label} · {c.freeBytes === null ? t("card.switcher.total", { total: formatBytes(c.sizeBytes) }) : t("card.switcher.freeOf", { free: formatBytes(c.freeBytes), total: formatBytes(c.sizeBytes) })}
                </small>
              </span>
              <HealthDot health={c.health} />
              {!c.writable ? (
                <span className="card-chip-lock" title={reason ?? ""}>
                  <Eye size={13} aria-hidden="true" /> {t("card.switcher.lookOnly")}
                </span>
              ) : null}
            </button>
          );
        })}
      </div>
      <button type="button" className="btn-ghost" onClick={() => void refreshCards()} aria-label={t("onboarding.refresh")}>
        <RefreshCw size={16} aria-hidden="true" />
      </button>
    </div>
  );
}
