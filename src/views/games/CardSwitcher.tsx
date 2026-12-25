/**
 * The card you are looking at, shown as an object at the top of the sidebar: a card picture in a capacity ring, its name (the picker itself), how much room
 * is left in plain words, a health chip and, for a card this app only looks at, a "Look only" chip. The main card is always look only.
 */
import { ChevronsUpDown, Lock, RefreshCw } from "lucide-react";
import { useId } from "react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { formatBytes } from "../../api/format";
import type { CardInfo, Health } from "../../api/types";
import { CardTile, CountUp, StatusPill } from "../../components/kit";
import type { PillTone } from "../../components/kit";
import { useGames } from "./GamesContext";

export function cardReasonText(card: CardInfo): string | null {
  if (card.writable) return null;
  if (card.reason === "main") return t("card.protected.main");
  if (card.reason === "rcm") return t("card.protected.rcm");
  return t("card.switcher.lookOnly");
}

const HEALTH_TONE: Record<Health, PillTone> = { ok: "good", attention: "warn", problem: "danger", unknown: "neutral" };

function optionText(c: CardInfo): string {
  return `${c.label}${c.writable ? "" : ` (${t("card.switcher.lookOnly")})`}`;
}

function RefreshButton() {
  const { refreshCards } = useGames();
  return (
    <button type="button" className="btn-quiet icon-only card-refresh" onClick={() => void refreshCards()} aria-label={t("card.refresh")} title={t("card.refresh")}>
      <RefreshCw size={16} aria-hidden="true" />
    </button>
  );
}

/** The health chip; with somewhere to go it is a button to Card health (which checks the card as it opens), so "Not checked yet" always has a next step. */
function HealthChip({ card, openHealth }: { card: CardInfo; openHealth?: () => void }) {
  const chip = <StatusPill tone={HEALTH_TONE[card.health]}>{t(`card.health.${card.health}` as StringKey)}</StatusPill>;
  if (!openHealth) return chip;
  return (
    <button type="button" className="card-health-link" onClick={openHealth} aria-label={t("card.health.open", { state: t(`card.health.${card.health}` as StringKey) })} title={t(card.health === "unknown" ? "card.health.open.check" : "card.health.open.look")}>
      {chip}
    </button>
  );
}

export function CardSwitcher({ openHealth }: { openHealth?: () => void } = {}) {
  const { cards, card, selectCard } = useGames();
  const id = useId();
  if (cards.length === 0) {
    return (
      <section className="card-tile" aria-label={t("card.tile.label")}>
        <div className="card-tile-top">
          <div className="card-tile-id">
            <span className="card-tile-role">{t("card.tile.label")}</span>
            <span className="card-tile-name">{t("card.switcher.none")}</span>
          </div>
          <RefreshButton />
        </div>
      </section>
    );
  }
  const used = card && card.freeBytes !== null && card.sizeBytes > 0 ? Math.round(((card.sizeBytes - card.freeBytes) / card.sizeBytes) * 100) : null;
  const reason = card ? cardReasonText(card) : null;
  // The free space counts to its value the first time the card is shown and eases when it changes (a plain text wherever motion is off).
  const space = card ? (card.freeBytes === null ? t("card.switcher.total", { total: formatBytes(card.sizeBytes) }) : <CountUp value={card.freeBytes} format={(free) => t("card.switcher.freeOf", { free: formatBytes(free), total: formatBytes(card.sizeBytes) })} />) : "";
  const picker = (
    <div className="card-picker">
      <label htmlFor={id} className="sr-only">
        {t("card.switcher.label")}
      </label>
      <div className="card-select">
        <select id={id} value={card?.id ?? ""} onChange={(e) => selectCard(e.target.value)} title={reason ?? undefined}>
          {cards.map((c) => (
            <option key={c.id} value={c.id}>
              {optionText(c)}
            </option>
          ))}
        </select>
        <ChevronsUpDown size={16} aria-hidden="true" />
      </div>
    </div>
  );
  return (
    <div className="card-tile-wrap">
      <CardTile
        picker={picker}
        kind={card ? t(`card.role.${card.role}` as StringKey) : t("card.tile.label")}
        usedPercent={used}
        space={space}
        health={card ? <HealthChip card={card} openHealth={openHealth} /> : null}
        extra={card && !card.writable ? <StatusPill tone="neutral" icon={<Lock size={13} aria-hidden="true" />}>{t("card.switcher.lookOnly")}</StatusPill> : null}
      />
      <RefreshButton />
    </div>
  );
}
