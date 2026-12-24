// ./src/views/games/RepairFlow.tsx
/**
 * A game whose move was left half done: a plain two-choice screen. The card cannot tell which way the move was heading, so
 * nothing is chosen for the person. Each choice is named by where the game ends up and says in one sentence what it does;
 * the chosen one goes through the usual review (PlanReview), progress and checks, like a move.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { t } from "../../i18n";
import { toUiError, useGamesApi } from "../../api/gamesApi";
import type { StringKey } from "../../i18n";
import type { RepairChoice, RepairPlan, UiError } from "../../api/types";
import { Disclosure, DoneBurst, Drawer, ErrorPanel, JobProgress, PlanReview, LoadingPanel } from "../../components/kit";
import { useGames, useJob } from "./GamesContext";

function outcome(game: string, choice: RepairChoice): string {
  return t(choice.finishes ? "repair.outcome.finish" : "repair.outcome.keep", { name: game, place: t(`repair.place.${choice.endsOn}` as StringKey) });
}

export function RepairFlow({ gameId, onClose }: { gameId: string; onClose: () => void }) {
  const api = useGamesApi();
  const { card } = useGames();
  const job = useJob();
  const [repair, setRepair] = useState<RepairPlan | null>(null);
  const [error, setError] = useState<UiError | null>(null);
  const [picked, setPicked] = useState<string | null>(null);
  const [reviewing, setReviewing] = useState(false);
  const loaded = useRef(false);

  // Reads the two ways out again (the first look, "Try again" after a failure, and a plan the card has outgrown).
  const load = useCallback(() => {
    if (!card) return;
    setError(null);
    setRepair(null);
    setPicked(null);
    setReviewing(false);
    api.planMoveRepair(card.id, gameId).then(setRepair, (raw) => setError(toUiError(raw)));
  }, [api, card, gameId]);

  useEffect(() => {
    if (!card || loaded.current) return;
    loaded.current = true;
    load();
  }, [card, load]);

  const choice = repair?.choices.find((c) => c.id === picked) ?? null;
  const run = async () => {
    if (!card || !choice) return;
    await job.run((onProgress) => api.runPlan(card.id, choice.plan.id, onProgress));
  };
  const retry = () => {
    const stale = job.error?.kind === "card_changed";
    job.reset();
    if (stale) load();
    else void run();
  };

  const idle = job.state === "idle";
  return (
    <Drawer label={t("repair.title")} onClose={onClose} locked={job.state === "running"}>
      {error ? <ErrorPanel error={error} onRetry={load} /> : null}
      {!repair && !error ? <LoadingPanel scene="card" size="sm" topic="repair" /> : null}
      {repair && idle && !reviewing ? (
        <>
          <p>{t("repair.intro", { name: repair.gameName })}</p>
          {repair.note ? <p className="drawer-note">{repair.note}</p> : null}
          <fieldset className="choice-set">
            <legend>{t("repair.pick")}</legend>
            {repair.choices.map((c) => (
              <label className="choice" key={c.id} data-picked={picked === c.id ? "true" : undefined}>
                <input type="radio" name="repair-choice" checked={picked === c.id} onChange={() => setPicked(c.id)} />
                <strong>{t(`repair.choice.${c.id}` as StringKey)}</strong>
                <span className="caption">{c.engineSummary || outcome(repair.gameName, c)}</span>
              </label>
            ))}
          </fieldset>
          {repair.evidence.length > 0 ? (
            <Disclosure label={t("repair.evidence")}>
              <pre className="details-box">{repair.evidence.join("\n")}</pre>
            </Disclosure>
          ) : null}
          <div className="wizard-footer">
            <button type="button" className="btn-secondary" onClick={onClose}>
              {t("common.cancel")}
            </button>
            <button type="button" className="btn-primary" disabled={!choice} onClick={() => setReviewing(true)}>
              {t("repair.continue")}
            </button>
          </div>
        </>
      ) : null}
      {repair && choice && idle && reviewing ? <PlanReview plan={choice.plan} confirmLabel={t(`repair.choice.${choice.id}` as StringKey)} onConfirm={() => void run()} onBack={() => setReviewing(false)} /> : null}
      {job.state === "running" && choice ? <JobProgress title={t(`repair.choice.${choice.id}` as StringKey)} progress={job.progress} steps={choice.plan.steps} onCancel={job.cancel} /> : null}
      {job.state === "error" && job.error ? <ErrorPanel error={job.error} onRetry={retry} /> : null}
      {job.state === "done" ? (
        <>
          <div className="done-head">
            <DoneBurst />
            <p className="plan-reassure">{job.result?.summary ?? t("run.done")}</p>
          </div>
          <div className="wizard-footer">
            <button type="button" className="btn-primary" onClick={onClose}>
              {t("common.done")}
            </button>
          </div>
        </>
      ) : null}
    </Drawer>
  );
}
