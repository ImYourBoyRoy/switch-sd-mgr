// ./src/views/care/MySdView.tsx
/**
 * My SD: one page for the card you chose. It opens with the answer (is the card up to date, and the one thing to do about it), then one status row
 * per area: start-up files, system software, apps, games and card checks, each with a verdict and a plain line; the long ones fold their details
 * behind the row. On a card this app may change, "Make this card current", "Update" and "Install" open the plan (say before), the staged work, and
 * the result with an Undo (show after); the main card is look only: a banner says so once and no button pretends otherwise. The page shows what it
 * knows at once (the engine's last answers with their age), then settles row by row as the engine's progress arrives; one slim strip says what is happening.
 */
import { useCallback, useState } from "react";
import { ChevronDown, ChevronRight, RefreshCw } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { formatBytes } from "../../api/format";
import { ErrorPanel, InlineLoader, LoadingStrip, SkeletonRows, Term } from "../../components/kit";
import { useGames } from "../games/GamesContext";
import { AllCards } from "./AllCards";
import type { RowContext } from "./CareRows";
import { AppsArea, ChecksArea, LookOnlyBanner, StarterArea, StartUpArea, SystemArea } from "./CareAreas";
import { GamesGroup } from "./CareGames";
import { moodOf, onlineLine, planPreview, planSentence } from "./careModel";
import type { CareMood } from "./careModel";
import type { CardStatus } from "../../api/careTypes";
import { useCare } from "./useCare";
import { CareChange } from "./CareChange";
import { CareRunsBar } from "./CareRunsBar";
import { useCareChange } from "./useCareChange";

function Hero({ status, mood, cardName, fresh, canChange, onMakeCurrent }: { status: CardStatus; mood: CareMood; cardName: string; fresh: boolean; canChange: boolean; onMakeCurrent: () => void }) {
  const preview = planPreview(status);
  const sentence = planSentence(preview);
  const behind = preview.updates;
  const ams = status.start_up.atmosphere.installed;
  const hekate = status.start_up.hekate.installed;
  let title: string;
  let detail: string | null = null;
  switch (mood) {
    case "behind":
      title = t("care.hero.behind", { count: behind });
      detail = sentence;
      break;
    case "current":
      title = t(fresh ? "care.hero.current" : "care.hero.current.saved");
      detail = t(fresh ? "care.hero.current.detail" : "care.hero.current.saved.detail", { atmosphere: ams ?? t("care.all.none"), hekate: hekate ?? t("care.all.none"), count: status.apps.counts.current });
      break;
    case "blank":
      title = t("care.hero.blank");
      detail = t("care.hero.blank.detail");
      break;
    case "format":
      title = t("care.hero.format");
      detail = t("care.hero.format.detail");
      break;
    case "closed":
      title = t("care.hero.closed", { name: cardName });
      detail = t("care.hero.closed.detail");
      break;
    default:
      title = t(`care.hero.other.${status.card.kind}` as StringKey);
      detail = t("care.hero.other.detail");
  }
  // Only a card that is behind has a button here; an empty card or a card with nothing to do has nothing to press (the page's Look again is the one action).
  const action = mood === "behind" ? t("care.action.makeCurrent") : null;
  return (
    <section className="care-hero" data-mood={mood} data-fresh={fresh ? "true" : "false"} aria-labelledby="care-hero-title">
      <div className="care-hero-copy">
        <h2 id="care-hero-title">{title}</h2>
        {detail ? <p>{detail}</p> : null}
      </div>
      {action ? (
        <div className="care-hero-act">
          {canChange ? (
            <button type="button" className="btn-primary care-make" onClick={onMakeCurrent}>
              {action}
            </button>
          ) : (
            <button type="button" className="btn-secondary care-make" aria-disabled="true" aria-describedby="care-why" onClick={(event) => event.preventDefault()}>
              {action}
            </button>
          )}
        </div>
      ) : null}
    </section>
  );
}

export function MySdView({ openGames, openLibrary, openHealth }: { openGames: () => void; openLibrary: () => void; openHealth: () => void }) {
  const { card, cards, selectCard } = useGames();
  const cardRef = card ? `card:${card.label}` : null;
  const care = useCare(cardRef);
  const [showCards, setShowCards] = useState(false);
  const status = care.status;
  const mood = status ? moodOf(status) : null;
  const cardName = card?.label ?? "";
  const lookOnly = card ? !card.writable : false;
  // This app may change a Switch card that is not look only. The engine refuses anything else again, whatever this page shows.
  const canChange = Boolean(card?.writable) && status?.card.kind === "switch_card" && status.card.writable && !status.card.is_main;
  const why = card?.reason === "main" || status?.card.is_main ? t("care.why.main") : lookOnly ? t("care.why.lookOnly") : t("care.why.other");
  // The page has one filled button: the hero's, when a card that may be changed is behind. Otherwise Look again is the one next step.
  const heroPrimary = mood === "behind" && canChange;
  const online = care.view ? onlineLine(care.view.online) : null;
  const fresh = care.view?.online.state === "checked";
  const network = care.view ? care.view.online.state === "checked" || care.view.online.state === "partial" : false;
  const [runsVersion, setRunsVersion] = useState(0);
  const changed = useCallback(() => {
    care.reload();
    setRunsVersion((v) => v + 1);
  }, [care.reload]); // eslint-disable-line react-hooks/exhaustive-deps
  const change = useCareChange(cardRef, changed);
  const ctx: RowContext = { card: cardRef ?? "", cardName, network, canChange, onChange: (label, items) => change.start(label, items) };
  const kindText = status ? t(`care.kind.${status.card.kind}` as StringKey) : "";
  const sizeText = status ? [status.card.size_bytes > 0 ? formatBytes(status.card.size_bytes) : null, status.card.free_bytes !== null ? t("common.free", { size: formatBytes(status.card.free_bytes) }) : null].filter(Boolean).join(", ") : "";
  const finished = care.justFinished && !care.working ? t("care.loading.done") : null;
  return (
    <div className="view care-view">
      <header className="care-head">
        <div className="care-head-copy">
          <h1>{t("care.title")}</h1>
          <p className="subtitle">
            {status ? (
              <>
                {cardName} · {status.card.kind === "switch_card" ? <Term glossary="glossary.card">{t("care.kind.memoryCard")}</Term> : kindText}
                {sizeText ? ` · ${sizeText}` : ""}
                {lookOnly && status.card.is_main ? ` · ${t("care.lookOnly.short")}` : ""}
              </>
            ) : (
              t("care.subtitle")
            )}
          </p>
        </div>
        <div className="care-head-actions">
          <button type="button" className={heroPrimary ? "btn-secondary" : "btn-primary"} onClick={care.lookAgain} disabled={care.working || !cardRef}>
            {care.working && !care.loading ? <InlineLoader hideLabel size="sm" /> : <RefreshCw size={16} aria-hidden="true" />} {t("care.lookAgain")}
          </button>
        </div>
      </header>
      <div className="care-meta">
        {online ? (
          <span className="care-fresh" data-tone={online.tone}>
            {online.text}
          </span>
        ) : (
          <span />
        )}
        {cards.length > 1 ? (
          <button type="button" className="care-fold" aria-expanded={showCards} onClick={() => setShowCards(!showCards)}>
            {showCards ? <ChevronDown size={16} aria-hidden="true" /> : <ChevronRight size={16} aria-hidden="true" />}
            {t("care.all.toggle", { count: cards.length })}
          </button>
        ) : null}
      </div>
      {showCards ? <AllCards selectedLabel={card?.label ?? null} version={runsVersion} onChoose={(label) => { const found = cards.find((c) => c.label === label); if (found) selectCard(found.id); }} /> : null}
      {care.error ? <ErrorPanel error={care.error} onRetry={care.lookAgain} /> : null}
      {status && lookOnly ? <LookOnlyBanner text={why} /> : null}
      {canChange && change.state.phase === "idle" ? <CareRunsBar cardRef={cardRef} version={runsVersion} onUndo={(run) => change.undo(run, t("care.undo.title"))} onFinish={(hash) => change.resume(hash, t("care.action.makeCurrent"))} /> : null}
      {care.working ? <LoadingStrip snapshot={care.snapshot} title={t("care.loading.title", { name: cardName })} slowNote={t("care.loading.slow")} /> : null}
      {finished ? <LoadingStrip snapshot={care.snapshot} title="" finished={finished} onGone={care.clearFinished} /> : null}
      {care.loading && !status ? <SkeletonRows kind="areas" count={5} /> : null}
      {status && mood ? (
        <div className="care-body" data-busy={care.working ? "true" : undefined}>
          <Hero status={status} mood={mood} cardName={cardName} fresh={fresh} canChange={canChange} onMakeCurrent={() => change.start(t("care.action.makeCurrent"))} />
          {status.card.kind === "blank" ? (
            <ul className="care-areas">
              <StarterArea status={status} />
            </ul>
          ) : null}
          {status.card.kind === "switch_card" ? (
            <ul className="care-areas">
              <StartUpArea status={status} ctx={ctx} />
              <SystemArea status={status} ctx={ctx} onLookCloser={care.lookCloser} closerBusy={care.working} />
              <AppsArea status={status} ctx={ctx} />
              <GamesGroup cardRef={cardRef ?? ""} cardId={card?.id ?? ""} openGames={openGames} openLibrary={openLibrary} />
              <ChecksArea status={status} openHealth={openHealth} />
            </ul>
          ) : null}
        </div>
      ) : null}
      <CareChange flow={change} confirmLabel={change.state.phase === "idle" ? "" : change.state.label} cardName={cardName} />
    </div>
  );
}
