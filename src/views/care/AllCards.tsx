// ./src/views/care/AllCards.tsx
/**
 * "All cards": every attached card on one quiet list, classified by what is ON it (the engine's `care_cards`: a few small file reads per
 * card, no network). Choosing a row makes that card the one My SD shows. The main card says it is look only, in the same words as everywhere.
 */
import { useEffect, useState } from "react";
import { HardDrive } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { formatBytes } from "../../api/format";
import { useGamesApi } from "../../api/gamesApi";
import type { CareCard } from "../../api/careTypes";
import { InlineLoader } from "../../components/kit";

function factsLine(card: CareCard): string {
  if (card.kind === "switch_card" && card.facts) {
    const { atmosphere, hekate } = card.facts;
    return t("care.all.facts", { atmosphere: atmosphere.version ?? t("care.all.none"), hekate: hekate.version ?? t("care.all.none") });
  }
  return t(`care.kind.${card.kind}.note` as StringKey);
}

/** `version` goes up after every change to a card, so the list says what is on each card NOW (a card that was just updated no longer shows its old versions). */
export function AllCards({ selectedLabel, version = 0, onChoose }: { selectedLabel: string | null; version?: number; onChoose: (label: string) => void }) {
  const api = useGamesApi();
  const [cards, setCards] = useState<CareCard[] | null>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let live = true;
    api.careCards().then(
      (view) => live && setCards(view.cards),
      () => {
        if (live) setFailed(true);
      },
    );
    return () => {
      live = false;
    };
  }, [api, version]);
  if (failed) return <p className="care-quiet">{t("care.all.failed")}</p>;
  if (!cards) return <InlineLoader label={t("care.all.loading")} />;
  return (
    <section className="care-all" aria-label={t("care.all.title")}>
      <p className="care-quiet">{t("care.all.count", { count: cards.length })}</p>
      <ul className="care-cards">
        {cards.map((card) => {
          const chosen = card.label === selectedLabel;
          return (
            <li key={card.device} className="care-card-row" data-chosen={chosen ? "true" : undefined}>
              <HardDrive size={18} aria-hidden="true" />
              <span className="care-main">
                <span className="care-name">{card.label ?? t("care.all.unnamed")}</span>
                <span className="care-sub">
                  {t(`care.kind.${card.kind}` as StringKey)}
                  {card.size_bytes > 0 ? ` · ${formatBytes(card.size_bytes)}` : ""} · {factsLine(card)}
                </span>
              </span>
              <span className="care-status">{card.is_main || !card.writable ? t("care.all.lookOnly") : ""}</span>
              <button type="button" className="btn-secondary care-act" aria-pressed={chosen} disabled={!card.label || chosen} onClick={() => card.label && onChoose(card.label)}>
                {chosen ? t("care.all.shown") : t("care.all.show")}
              </button>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
