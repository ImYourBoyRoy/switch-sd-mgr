// ./src/views/games/CloneView.tsx
/**
 * Clone card as five steps: 1 the card to copy from, 2 where the copy goes (what will be erased, the size check), 3 what to copy (a few clear choices
 * with sizes, the suggested ones ticked), 4 the review (said before) and 5 the result (shown after). A step indicator is always visible, each step has one
 * primary action, a summary rail keeps the choices in sight on a wide window and the page is one column on a phone. The engine only PLANS a clone, so the
 * result says honestly that nothing was written. The plan is read again after every change (read-only); the next step stays closed until it is executable.
 */
import { useEffect, useMemo, useRef, useState } from "react";
import { Layers } from "lucide-react";
import { t } from "../../i18n";
import { formatBytes } from "../../api/format";
import type { ClonePlan } from "../../api/types";
import { Button, EmptyState, ErrorPanel, LiveLoader, ScreenHead, Stepper, useSnapshotOf } from "../../components/kit";
import { useGames } from "./GamesContext";
import { CloneRail, ResultStep, ReviewStep } from "./CloneFinish";
import type { CloneNames } from "./CloneFinish";
import { PartsStep } from "./ClonePartsStep";
import { SourceStep, TargetStep } from "./CloneSteps";
import { CLONE_STEPS, activeLayout, buildCloneRequest, cloneButton, cloneDestination, cloneDestinationCards, cloneSourceCards, initialChoices, nextBlock, spaceCheckOf } from "./cloneState";
import type { CloneChoices, CloneStep, NextBlock } from "./cloneState";
import { useClonePlan } from "./useClonePlan";

const BLOCK_TEXT: Record<NextBlock, Parameters<typeof t>[0]> = {
  noSource: "clone.block.noSource",
  noDest: "clone.button.noDest",
  checking: "clone.button.checking",
  noLayout: "clone.button.noLayout",
  over: "clone.button.over",
  refused: "clone.button.refused",
  ready: "clone.button.ready",
  error: "clone.button.error",
};

const NEXT_LABEL: Record<Exclude<CloneStep, "result">, Parameters<typeof t>[0]> = {
  from: "clone.next.to",
  to: "clone.next.parts",
  parts: "clone.next.review",
  review: "clone.next.preview",
};

export function CloneView({ debounceMs }: { debounceMs?: number } = {}) {
  const { cards, card } = useGames();
  const [choices, setChoices] = useState<CloneChoices>(() => initialChoices(cards, card));
  const [step, setStep] = useState<CloneStep>("from");
  // The request needs the categories of the last plan (to say which ones to keep once a tick was changed).
  const lastPlan = useRef<ClonePlan | null>(null);
  const request = useMemo(() => buildCloneRequest(choices, lastPlan.current), [choices]);
  const { plan, error, loading, stale, progress, retry, cancel } = useClonePlan(request, debounceMs);
  const readSnapshot = useSnapshotOf(progress);
  lastPlan.current = plan;

  const sources = cloneSourceCards(cards);

  // The layout we suggest is ticked for the person once the first plan arrives; they can pick another one.
  const picked = useRef<string | null>(null);
  useEffect(() => {
    if (!plan || choices.layout || picked.current === choices.source) return;
    const suggested = plan.layouts.find((l) => l.recommended && l.available);
    if (suggested) {
      picked.current = choices.source;
      setChoices((c) => (c.layout ? c : { ...c, layout: suggested.id }));
    }
  }, [plan, choices.layout, choices.source]);

  // Cards that show up after the screen opened (or came back): start from the usual choices.
  useEffect(() => {
    if (choices.source === null && cloneSourceCards(cards).length > 0) setChoices(initialChoices(cards, card));
  }, [cards, card, choices.source]);

  if (sources.length === 0) {
    return (
      <div className="view care-view clone-view">
        <ScreenHead title={t("clone.title")} subtitle={t("clone.subtitle")} />
        <EmptyState icon={<Layers size={36} strokeWidth={1.5} />} title={t("clone.source.none")} />
      </div>
    );
  }

  // Every change is made on the latest choices (never on the ones a handler saw when it was drawn), so two quick changes cannot undo each other.
  const edit = (change: (c: CloneChoices) => CloneChoices) => setChoices(change);
  const pickSource = (id: string) => {
    const dests = cloneDestinationCards(cards, id);
    edit((c) => ({ ...c, source: id, layout: null, overrides: {}, skipGames: [], skipFolders: [], destCardId: dests.some((d) => d.id === c.destCardId) ? c.destCardId : (dests[0]?.id ?? null) }));
  };

  const sourceCard = cards.find((c) => c.id === choices.source) ?? null;
  const destination = cloneDestination(choices);
  const names: CloneNames = {
    source: sourceCard?.label ?? "",
    dest: destination.kind === "card" ? (cards.find((c) => c.id === destination.cardId)?.label ?? "") : destination.kind === "size" ? formatBytes(destination.bytes) : "",
    toCard: destination.kind === "card",
  };
  const layout = plan ? activeLayout(plan, choices) : undefined;
  const space = plan && !stale ? spaceCheckOf(layout) : null;
  const button = cloneButton(plan, { stale, loading, failed: error !== null });
  const block = nextBlock(step, choices, button);
  const mainRefusal = error !== null && (error.kind === "clone_main_card" || error.kind === "clone_same_card");
  const index = CLONE_STEPS.indexOf(step);
  const back = index > 0 ? CLONE_STEPS[index - 1] : null;
  const forward = step === "result" ? null : CLONE_STEPS[index + 1];
  const restart = () => {
    picked.current = null;
    setChoices(initialChoices(cards, card));
    setStep("from");
  };

  return (
    <div className="view care-view clone-view">
      <ScreenHead title={t("clone.title")} subtitle={t("clone.subtitle")} />
      <Stepper label={t("clone.steps.label")} current={step} steps={CLONE_STEPS.map((id) => ({ id, label: t(`clone.step.${id}` as const) }))} />
      <div className="clone-layout-grid">
        <div className="clone-main">
          {error && step !== "from" ? (
            <>
              <ErrorPanel error={error} onRetry={retry} />
              {mainRefusal && error.detail ? <p className="clone-engine-says">{error.detail}</p> : null}
            </>
          ) : null}
          {step === "from" ? <SourceStep cards={sources} choices={choices} plan={plan} stale={stale} onPick={pickSource} /> : null}
          {step === "to" ? <TargetStep cards={cards} choices={choices} sourceLabel={names.source} space={space} edit={edit} /> : null}
          {step === "parts" ? (
            !plan && !error ? (
              <LiveLoader
                scene="card"
                snapshot={readSnapshot.message ? readSnapshot : { ...readSnapshot, message: t("clone.progress.reading") }}
                title={t("loader.title.card")}
                note={t("clone.loading")}
                actions={
                  <button type="button" className="btn-ghost" onClick={cancel}>
                    {t("clone.loading.stop")}
                  </button>
                }
              />
            ) : (
              <PartsStep plan={plan} choices={choices} stale={stale || loading} edit={edit} />
            )
          ) : null}
          {step === "review" && plan ? <ReviewStep plan={plan} choices={choices} names={names} /> : null}
          {step === "result" && plan ? <ResultStep plan={plan} names={names} /> : null}
        </div>
        <CloneRail plan={plan} choices={choices} names={names} />
      </div>

      <div className="wizard-footer clone-nav">
        <p className="clone-nav-note" id="clone-nav-note" aria-live="polite">
          {step === "result" ? t("clone.result.safe") : block ? (stale || loading) && step === "parts" ? t("clone.updating") : t(BLOCK_TEXT[block]) : ""}
        </p>
        <div className="clone-nav-actions">
          {back && step !== "result" ? (
            <Button size="lg" onClick={() => setStep(back)}>
              {t("clone.back")}
            </Button>
          ) : null}
          {step === "result" ? (
            <>
              <Button size="lg" onClick={() => setStep("review")}>
                {t("clone.back.review")}
              </Button>
              <Button variant="primary" size="lg" onClick={restart}>
                {t("clone.again")}
              </Button>
            </>
          ) : (
            <Button variant="primary" size="lg" disabled={block !== null && block !== "ready"} aria-describedby="clone-nav-note" onClick={() => forward && setStep(forward)}>
              {t(NEXT_LABEL[step])}
            </Button>
          )}
        </div>
      </div>
    </div>
  );
}
