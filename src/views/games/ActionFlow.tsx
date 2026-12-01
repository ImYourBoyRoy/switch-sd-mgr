// ./src/views/games/ActionFlow.tsx
/**
 * One reusable flow for single changes: plan, review, run, then Undo (an update or a fix) or Move back (a move).
 * A move shows its four plain steps in the review (copy, permission, tidy, check). Removing is its own flow
 * (RemoveFlow): it is final and asks first.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { t } from "../../i18n";
import { toUiError, useGamesApi } from "../../api/gamesApi";
import type { Game, Plan, StorageKind, UiError } from "../../api/types";
import { Drawer, ErrorPanel, JobProgress, PlanReview, LoadingPanel, UndoBar, useToast } from "../../components/kit";
import { confirmFor } from "./actionLabels";
import { useGames, useJob } from "./GamesContext";

export type ActionRequest = { kind: "move"; game: Game; to: StorageKind } | { kind: "update"; game: Game } | { kind: "fix" };

function labelFor(request: ActionRequest): string {
  if (request.kind === "move") return request.to === "card" ? t("drawer.action.moveToCard") : t("drawer.action.moveToConsole");
  if (request.kind === "fix") return t("fix.title");
  return t("drawer.action.update");
}

export function ActionFlow({ request, onClose, onFollowUp }: { request: ActionRequest; onClose: () => void; onFollowUp?: (next: ActionRequest) => void }) {
  const api = useGamesApi();
  const { card } = useGames();
  const toast = useToast();
  const job = useJob();
  const [plan, setPlan] = useState<Plan | null>(null);
  const [planError, setPlanError] = useState<UiError | null>(null);
  const [undoId, setUndoId] = useState<string | null>(null);
  const planned = useRef(false);

  const makePlan = useCallback(() => {
    if (!card) return;
    setPlan(null);
    setPlanError(null);
    const make = async (): Promise<Plan> => {
      if (request.kind === "move") return api.planMove(card.id, request.game.id, request.to);
      if (request.kind === "fix") return api.planFix(card.id);
      return (await api.planUpdates(card.id)).plan;
    };
    make().then(setPlan, (raw) => setPlanError(toUiError(raw)));
  }, [api, card, request]);

  useEffect(() => {
    if (planned.current) return;
    planned.current = true;
    makePlan();
  }, [makePlan]);

  const start = async () => {
    if (!card || !plan) return;
    const outcome = await job.run((onProgress) => api.runPlan(card.id, plan.id, onProgress));
    if (outcome?.undoId) setUndoId(outcome.undoId);
  };

  const doUndo = async () => {
    if (!card || !undoId) return;
    const outcome = await job.run((onProgress) => api.undo(card.id, undoId, onProgress));
    if (outcome) {
      setUndoId(null);
      toast.push({ tone: "good", text: t("backups.done") });
      onClose();
    }
  };

  // A stale plan ("the card changed") cannot be run again: make a fresh one and show it for approval.
  const retryRun = () => {
    const stale = job.error?.kind === "card_changed";
    job.reset();
    if (stale) makePlan();
    else void start();
  };

  const isMove = request.kind === "move";
  return (
    <Drawer label={labelFor(request)} onClose={onClose} locked={job.state === "running"}>
      {planError ? <ErrorPanel error={planError} onRetry={makePlan} /> : null}
      {!plan && !planError ? <LoadingPanel scene="card" size="sm" topic="plan" /> : null}
      {plan && job.state === "idle" ? <PlanReview plan={plan} confirmLabel={confirmFor(request)} onConfirm={() => void start()} onBack={onClose} /> : null}
      {job.state === "running" ? <JobProgress title={labelFor(request)} progress={job.progress} onCancel={job.cancel} /> : null}
      {job.state === "error" && job.error ? (
        <>
          <ErrorPanel error={job.error} onRetry={retryRun} />
          {isMove ? <p className="job-note">{t("move.partial")}</p> : null}
        </>
      ) : null}
      {job.state === "done" ? (
        <>
          {isMove ? (
            // A move has no Undo: moving the game back is the way back.
            <>
              <p className="plan-reassure">{job.result?.summary ?? t("run.done")}</p>
              <p className="drawer-note">{t("move.backHint")}</p>
              {onFollowUp ? (
                <button type="button" className="btn-secondary" onClick={() => onFollowUp({ kind: "move", game: request.game, to: request.to === "card" ? "console" : "card" })}>
                  {t("move.back")}
                </button>
              ) : null}
            </>
          ) : (
            <UndoBar message={job.result?.summary ?? t("run.done")} onUndo={() => void doUndo()} onDismiss={onClose} />
          )}
          <button type="button" className="btn-primary" onClick={onClose}>
            {t("common.done")}
          </button>
        </>
      ) : null}
    </Drawer>
  );
}
