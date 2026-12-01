/**
 * The card you are looking at: a compact selector at the top of the sidebar and one quiet line about the chosen card
 * (space left, health in words, look-only). The main card is always shown as look-only.
 */
import { CircleAlert, CircleCheck, CircleHelp, RefreshCw } from "lucide-react";
import { useId } from "react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { formatBytes } from "../../api/format";
import type { CardInfo, Health } from "../../api/types";
import { useGames } from "./GamesContext";

export function cardReasonText(card: CardInfo): string | null {
  if (card.writable) return null;
  if (card.reason === "main") return t("card.protected.main");
  if (card.reason === "rcm") return t("card.protected.rcm");
  return t("card.switcher.lookOnly");
}

function HealthMark({ health }: { health: Health }) {
  const Icon = health === "ok" ? CircleCheck : health === "unknown" ? CircleHelp : CircleAlert;
  return <Icon size={14} aria-hidden="true" />;
}

function optionText(c: CardInfo): string {
  return `${t(`card.role.${c.role}` as StringKey)} · ${c.label}${c.writable ? "" : ` (${t("card.switcher.lookOnly")})`}`;
}

export function CardSwitcher() {
  const { cards, card, selectCard, refreshCards } = useGames();
  const id = useId();
  if (cards.length === 0) {
    return (
      <div className="card-picker">
        <span className="nav-heading">{t("card.switcher.label")}</span>
        <div className="card-picker-row">
          <span className="card-facts">{t("card.switcher.none")}</span>
          <button type="button" className="btn-ghost icon-only toolbar-end" onClick={() => void refreshCards()} aria-label={t("card.refresh")} title={t("card.refresh")}>
            <RefreshCw size={16} aria-hidden="true" />
          </button>
        </div>
      </div>
    );
  }
  const used = card && card.freeBytes !== null && card.sizeBytes > 0 ? Math.round(((card.sizeBytes - card.freeBytes) / card.sizeBytes) * 100) : null;
  const reason = card ? cardReasonText(card) : null;
  return (
    <div className="card-picker">
      <label htmlFor={id}>{t("card.switcher.label")}</label>
      <div className="card-picker-row">
        <select id={id} value={card?.id ?? ""} onChange={(e) => selectCard(e.target.value)} title={reason ?? undefined}>
          {cards.map((c) => (
            <option key={c.id} value={c.id}>
              {optionText(c)}
            </option>
          ))}
        </select>
        <button type="button" className="btn-ghost icon-only" onClick={() => void refreshCards()} aria-label={t("card.refresh")} title={t("card.refresh")}>
          <RefreshCw size={16} aria-hidden="true" />
        </button>
      </div>
      {card ? (
        <>
          {used !== null ? (
            <div className="card-meter" role="img" aria-label={t("card.switcher.freeOf", { free: formatBytes(card.freeBytes ?? 0), total: formatBytes(card.sizeBytes) })}>
              <span style={{ width: `${used}%` }} />
            </div>
          ) : null}
          <div className="card-facts">
            <span>{card.freeBytes === null ? t("card.switcher.total", { total: formatBytes(card.sizeBytes) }) : t("card.switcher.freeOf", { free: formatBytes(card.freeBytes), total: formatBytes(card.sizeBytes) })}</span>
            <span className="card-state" data-health={card.health}>
              <HealthMark health={card.health} />
              {t(`card.health.${card.health}` as StringKey)}
            </span>
            {!card.writable ? <span title={reason ?? undefined}>{t("card.switcher.lookOnly")}</span> : null}
          </div>
        </>
      ) : null}
    </div>
  );
}
