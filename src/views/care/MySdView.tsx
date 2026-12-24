// ./src/views/care/MySdView.tsx
/**
 * My SD: the card at a glance, in one window with no scrolling at 1280 by 800. It opens with the answer (a panel with the one sentence about the card and the
 * one button), then the tiles (start-up files, firmware, homebrew, games, your own files), each a whole target with a status pill, one plain line and one
 * action, then a slim strip for the card checks. The Game names list is no longer here (it is in Settings). The long lists live on Homebrew and Firmware. On a card this app may change, "Update all" and "Update" open the plan (say before), the staged work, and the result
 * with an Undo (show after); the main card is look only: a banner says so once and no button pretends otherwise. The page shows what it knows at once (the
 * engine's last answers with their age), then settles as the engine's progress arrives; one slim strip says what is happening.
 */
import { useState } from "react";
import { ChevronDown, ChevronRight } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { Button, ErrorPanel, LoadingStrip, SkeletonRows, SummaryPanel, TileTarget } from "../../components/kit";
import { useGames } from "../games/GamesContext";
import { AllCards } from "./AllCards";
import type { RowContext } from "./CareRows";
import { CareChange } from "./CareChange";
import { CareFresh, CareHeader, cardLine } from "./CareHeader";
import { CareRunsBar } from "./CareRunsBar";
import { GamesTile } from "./CareGames";
import { OwnFilesTile } from "../own/OwnFilesTile";
import { ChecksStrip, HomebrewTile, LookOnlyBanner, StarterPanel, StartUpTile, SystemTile } from "./CareTiles";
import { emummcLayoutOf, moodOf, panelMood, planPreview, planSentence, firmwareUnread } from "./careModel";
import type { CareMood } from "./careModel";
import type { CardStatus } from "../../api/careTypes";
import { useCareScreen } from "./useCareScreen";
import { useAutoChecks } from "./useAutoChecks";

/** The panel's sentence and the lines under it, for each mood of the card. */
function panelWords(status: CardStatus, mood: CareMood, cardName: string, fresh: boolean, canSetUp: boolean): { title: string; detail: string | null } {
  const preview = planPreview(status);
  switch (mood) {
    case "behind":
      return { title: t("care.hero.behind", { count: preview.updates }), detail: planSentence(preview) ?? t("care.hero.behind.detail") };
    case "current":
      return {
        title: t(fresh ? "care.hero.current" : "care.hero.current.saved"),
        detail: t(fresh ? "care.hero.current.detail" : "care.hero.current.saved.detail", { atmosphere: status.start_up.atmosphere.installed ?? t("care.all.none"), hekate: status.start_up.hekate.installed ?? t("care.all.none"), count: status.apps.counts.current }),
      };
    case "blank":
      return { title: t("care.hero.blank"), detail: canSetUp ? t("care.hero.blank.setup") : t("care.hero.blank.detail") };
    case "format":
      return { title: t("care.hero.format"), detail: t("care.hero.format.detail") };
    case "closed":
      return { title: t("care.hero.closed", { name: cardName }), detail: t("care.hero.closed.detail") };
    default:
      return { title: t(`care.hero.other.${status.card.kind}` as StringKey), detail: t("care.hero.other.detail") };
  }
}

export function MySdView({ openGames, openLibrary, openHealth, openHomebrew, openSystem }: { openGames: () => void; openLibrary: () => void; openHealth: () => void; openHomebrew: () => void; openSystem: () => void }) {
  const { card, cards, selectCard } = useGames();
  const { cardRef, cardName, care, change, canChange, canSetUp, lookOnly, why, network, runsVersion, leaveAlone, leaving } = useCareScreen();
  const [showCards, setShowCards] = useState(false);
  const status = care.status;
  const mood = status ? moodOf(status) : null;
  const fresh = care.view?.online.state === "checked";
  const finished = care.justFinished && !care.working ? t("care.loading.done") : null;
  const ctx: RowContext = { card: cardRef ?? "", cardName, network, canChange, onChange: (label, items) => change.start(label, items), onLeaveAlone: leaveAlone, leaving };
  // After the first look the card's firmware is read and the whole card is checked, read-only and without a button; never while a change is going on.
  const checks = useAutoChecks({
    cardId: card?.id ?? null,
    ready: Boolean(status && status.card.kind === "switch_card" && status.card.readable && change.state.phase === "idle"),
    looking: care.working,
    wantsCloser: Boolean(status && firmwareUnread(status)),
    lookCloser: care.lookCloser,
    view: care.view,
  });
  const words = status && mood ? panelWords(status, mood, cardName, fresh, canSetUp) : null;
  const behind = status ? planPreview(status).updates : 0;
  const action =
    mood === "behind" ? (
      canChange ? (
        <Button variant="primary" size="lg" onClick={() => change.start(t("care.action.makeCurrent"))}>
          {t("care.hero.action", { count: behind })}
        </Button>
      ) : (
        // The change is not available on this card: the button is there so the page does not look broken, says why when it is reached, and does nothing.
        <Button variant="secondary" size="lg" aria-disabled="true" aria-describedby="care-why" onClick={(event) => event.preventDefault()}>
          {t("care.hero.action", { count: behind })}
        </Button>
      )
    ) : mood === "blank" && canSetUp ? (
      // An empty card: the plan adds Atmosphere, Hekate and the starter apps; the review lets the person untick any of them before anything is written.
      <Button variant="primary" size="lg" onClick={() => change.start(t("care.action.setUp"))}>
        {t("care.hero.setup.action")}
      </Button>
    ) : null;
  return (
    <div className="view care-view my-sd">
      <CareHeader title={t("care.title")} subtitle={cardLine(status, cardName, t("care.subtitle"))} lookAgain={care.lookAgain} working={care.working} loading={care.loading} disabled={!cardRef} primary={(mood === "behind" && Boolean(canChange)) || (mood === "blank" && canSetUp)} />
      <CareFresh view={care.view} />
      {care.error ? <ErrorPanel error={care.error} onRetry={care.lookAgain} /> : null}
      {status && lookOnly ? <LookOnlyBanner text={why} /> : null}
      {(canChange || canSetUp) && change.state.phase === "idle" ? <CareRunsBar cardRef={cardRef} version={runsVersion} onUndo={(run) => change.undo(run, t("care.undo.title"))} onFinish={(hash) => change.resume(hash, t("care.action.makeCurrent"))} /> : null}
      {care.working ? <LoadingStrip snapshot={care.snapshot} title={t("care.loading.title", { name: cardName })} slowNote={t("care.loading.slow")} /> : null}
      {finished ? <LoadingStrip snapshot={care.snapshot} title="" finished={finished} onGone={care.clearFinished} /> : null}
      {care.loading && !status ? <SkeletonRows kind="areas" count={4} /> : null}
      {status && mood && words ? (
        <div className="care-body" data-busy={care.working ? "true" : undefined}>
          <SummaryPanel mood={panelMood(mood, fresh)} title={words.title} action={action} id="care-hero-title">
            {words.detail ? <p>{words.detail}</p> : null}
          </SummaryPanel>
          {status.card.kind === "blank" ? <StarterPanel status={status} /> : null}
          {status.card.kind === "switch_card" ? (
            <>
              <div className="stat-grid">
                <StartUpTile status={status} ctx={ctx} openHomebrew={openHomebrew} />
                <SystemTile status={status} ctx={ctx} onLookCloser={care.lookCloser} closerBusy={care.working} openSystem={openSystem} />
                <HomebrewTile status={status} ctx={ctx} openHomebrew={openHomebrew} />
                <TileTarget onOpen={openGames}>
                  <GamesTile cardRef={cardRef ?? ""} cardId={card?.id ?? ""} openGames={openGames} openLibrary={openLibrary} />
                </TileTarget>
                <OwnFilesTile cardRef={cardRef ?? ""} cardName={cardName} canChange={Boolean(canChange)} />
              </div>
              <ChecksStrip status={status} openHealth={openHealth} checks={checks} />
            </>
          ) : null}
        </div>
      ) : null}
      {cards.length > 1 ? (
        <div className="care-all-wrap">
          <button type="button" className="care-fold" aria-expanded={showCards} onClick={() => setShowCards(!showCards)}>
            {showCards ? <ChevronDown size={16} aria-hidden="true" /> : <ChevronRight size={16} aria-hidden="true" />}
            {t("care.all.toggle", { count: cards.length })}
          </button>
          {showCards ? (
            <AllCards
              selectedLabel={card?.label ?? null}
              version={runsVersion}
              onChoose={(label) => {
                const found = cards.find((c) => c.label === label);
                if (found) selectCard(found.id);
              }}
            />
          ) : null}
        </div>
      ) : null}
      <CareChange flow={change} confirmLabel={change.state.phase === "idle" ? "" : change.state.label} cardName={cardName} layout={status ? emummcLayoutOf(status) : null} />
    </div>
  );
}
