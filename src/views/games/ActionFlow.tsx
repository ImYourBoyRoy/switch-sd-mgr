// ./src/views/games/ActionFlow.tsx
/** One reusable flow for single-game changes: plan, review, (typed confirm when destructive), run, undo. */
import { useEffect, useRef, useState } from "react";
import { t } from "../../i18n";
import { toUiError, useGamesApi } from "../../api/gamesApi";
import type { Game, Plan, StorageKind, UiError } from "../../api/types";
import { ConfirmDialog, Drawer, ErrorPanel, JobProgress, PlanReview, Skeleton, UndoBar, useToast } from "../../components/kit";
import { useGames, useJob } from "./GamesContext";

export type ActionRequest =
  | { kind: "remove"; game: Game; parts: "everything" | "extras" | "update" }
  | { kind: "move"; game: Game; to: StorageKind }
  | { kind: "update"; game: Game };

function labelFor(request: ActionRequest): string {
  if (request.kind === "remove") return request.parts === "everything" ? t("drawer.action.removeAll") : request.parts === "extras" ? t("drawer.action.removeExtras") : t("drawer.action.removeUpdate");
  if (request.kind === "move") return request.to === "card" ? t("drawer.action.moveToCard") : t("drawer.action.moveToConsole");
  return t("drawer.action.update");
}

export function ActionFlow({ request, onClose }: { request: ActionRequest; onClose: () => void }) {
  const api = useGamesApi();
  const { card } = useGames();
  const toast = useToast();
  const job = useJob();
  const [plan, setPlan] = useState<Plan | null>(null);
  const [planError, setPlanError] = useState<UiError | null>(null);
  const [confirming, setConfirming] = useState(false);
  const [undoId, setUndoId] = useState<string | null>(null);
  const planned = useRef(false);

  useEffect(() => {
    if (!card || planned.current) return;
    planned.current = true;
    const make = async (): Promise<Plan> => {
      if (request.kind === "remove") return api.planRemove(card.id, request.game.id, request.parts);
      if (request.kind === "move") return api.planMove(card.id, request.game.id, request.to);
      return (await api.planUpdates(card.id)).plan;
    };
    make().then(setPlan, (raw) => setPlanError(toUiError(raw)));
  }, [api, card, request]);

  const start = async () => {
    if (!card || !plan) return;
    setConfirming(false);
    const outcome = await job.run((onProgress) => api.runPlan(card.id, plan.id, onProgress));
    if (outcome?.undoId) setUndoId(outcome.undoId);
    if (outcome) toast.push({ tone: "good", text: t("run.done") });
  };

  const onConfirmPressed = () => {
    if (request.kind === "remove" && request.parts === "everything") setConfirming(true);
    else void start();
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

  return (
    <Drawer label={labelFor(request)} onClose={onClose}>
      <h2>{labelFor(request)}</h2>
      {planError ? <ErrorPanel error={planError} onRetry={() => { planned.current = false; setPlanError(null); setPlan(null); }} /> : null}
      {!plan && !planError ? <Skeleton height={140} /> : null}
      {plan && job.state === "idle" ? <PlanReview plan={plan} onConfirm={onConfirmPressed} onBack={onClose} confirmLabel={request.kind === "remove" ? t("remove.confirm") : undefined} /> : null}
      {job.state === "running" ? <JobProgress title={labelFor(request)} progress={job.progress} onCancel={job.cancel} /> : null}
      {job.state === "error" && job.error ? <ErrorPanel error={job.error} onRetry={() => { job.reset(); void start(); }} /> : null}
      {job.state === "done" ? (
        <>
          <UndoBar message={job.result?.summary ?? t("run.done")} onUndo={() => void doUndo()} onDismiss={onClose} />
          <button type="button" className="btn-primary" onClick={onClose}>
            {t("common.done")}
          </button>
        </>
      ) : null}
      {confirming && request.kind === "remove" ? (
        <ConfirmDialog
          title={t("remove.title", { name: request.game.name })}
          body={t("remove.body", { name: request.game.name, size: String(Math.round(request.game.sizeBytes / 1e8) / 10) + " GB" })}
          confirmLabel={t("remove.confirm")}
          requireText={request.game.name}
          onConfirm={() => void start()}
          onCancel={() => setConfirming(false)}
        />
      ) : null}
    </Drawer>
  );
}
