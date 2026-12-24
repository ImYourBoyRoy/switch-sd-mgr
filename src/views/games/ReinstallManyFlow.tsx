// ./src/views/games/ReinstallManyFlow.tsx
/**
 * "Install again" for several archived games at once, in place: one plan and one review that lists every game with its parts and the total to copy, one apply with the
 * usual progress, one check afterwards. The engine plans one storage at a time (an archived game has no home on the card yet, so the plan takes the storage it is told),
 * so games whose console entries live in the memory card and in the console storage are two steps, the memory card first, and the screen says so before it starts.
 * The files are looked up in the game library only when this opens (`findReinstallMany`): the answer of the list was a preview, this is the real thing.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { FolderOpen } from "lucide-react";
import { t } from "../../i18n";
import { toUiError, useGamesApi } from "../../api/gamesApi";
import type { Game, Plan, UiError } from "../../api/types";
import { Button, DoneBurst, Drawer, ErrorPanel, ErrorParts, JobProgress, LoadingPanel, PlanReview, UndoBar, useToast } from "../../components/kit";
import { groupByStorage } from "./archivedModel";
import type { Where } from "./archivedModel";
import { useGames, useJob } from "./GamesContext";
import { findReinstallMany } from "./reinstall";
import type { ManyFound } from "./reinstall";

const whereWords = (storage: Where) => t(storage === "card" ? "archived.where.card" : "archived.where.console");

export function ReinstallManyFlow({ games, onClose, onOpenFolders }: { games: Game[]; onClose: () => void; /** Where the person goes when the folders hold none of the games any more. */ onOpenFolders?: () => void }) {
  const api = useGamesApi();
  const { card } = useGames();
  const toast = useToast();
  const job = useJob();
  const groups = useMemo(() => groupByStorage(games), [games]);
  const [step, setStep] = useState(0);
  const [plan, setPlan] = useState<Plan | null>(null);
  const [found, setFound] = useState<ManyFound | null>(null);
  const [planError, setPlanError] = useState<UiError | null>(null);
  const [undoId, setUndoId] = useState<string | null>(null);
  const [brought, setBrought] = useState(0);
  const planned = useRef<number | null>(null);
  const group = groups[step];
  const last = step >= groups.length - 1;

  const makePlan = useCallback(() => {
    if (!card || !group) return;
    setPlan(null);
    setFound(null);
    setPlanError(null);
    const make = async () => {
      const result = await findReinstallMany(api, card.id, group.games);
      setFound(result);
      if (result.foundIds.length === 0) return null;
      return api.planAdd(card.id, { foundIds: result.foundIds, storage: group.storage });
    };
    make().then((made) => made && setPlan(made), (raw) => setPlanError(toUiError(raw)));
  }, [api, card, group]);

  useEffect(() => {
    if (planned.current === step) return;
    planned.current = step;
    makePlan();
  }, [makePlan, step]);

  const start = async () => {
    if (!card || !plan) return;
    const outcome = await job.run((onProgress) => api.runPlan(card.id, plan.id, onProgress));
    if (outcome) {
      setBrought(found?.brought.length ?? 0);
      if (outcome.undoId) setUndoId(outcome.undoId);
    }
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
  const retryRun = () => {
    const stale = job.error?.kind === "card_changed";
    job.reset();
    if (stale) makePlan();
    else void start();
  };
  const next = () => {
    job.reset();
    setUndoId(null);
    setStep(step + 1);
  };

  const nothingFound = found !== null && found.foundIds.length === 0;
  const idle = job.state === "idle";
  const title = t("archived.many.title", { count: games.length });
  return (
    <Drawer label={title} onClose={onClose} locked={job.state === "running"}>
      {groups.length > 1 && idle ? <p className="drawer-note">{t("archived.many.steps")}</p> : null}
      {groups.length > 1 && group ? <p className="archived-step">{t("archived.many.step", { n: step + 1, total: groups.length, where: whereWords(group.storage) })}</p> : null}
      {planError ? <ErrorPanel error={planError} onRetry={makePlan} /> : null}
      {!plan && !planError && !nothingFound ? <LoadingPanel scene="card" size="sm" topic="plan" /> : null}
      {nothingFound && idle ? (
        <ErrorParts calm id="archived-many-blocked" what={t("archived.many.blocked.what", { count: group?.games.length ?? 0 })} safe={t("archived.many.blocked.safe")} next={t("archived.many.blocked.next")}>
          <div className="error-actions">
            {onOpenFolders ? (
              <Button variant="primary" size="lg" icon={<FolderOpen size={18} aria-hidden="true" />} onClick={onOpenFolders}>
                {t("reinstall.blocked.action.open")}
              </Button>
            ) : null}
            {!last ? <Button onClick={next}>{t("archived.many.next", { where: whereWords(groups[step + 1].storage) })}</Button> : null}
          </div>
        </ErrorParts>
      ) : null}
      {plan && idle && found ? (
        <>
          <p>{t("archived.many.intro", { count: found.brought.length })}</p>
          {found.left.length > 0 ? <p className="drawer-note">{t("archived.many.left", { count: found.left.length })}</p> : null}
        </>
      ) : null}
      {plan && idle ? <PlanReview plan={plan} confirmLabel={t("archived.many.confirm", { count: found?.brought.length ?? 0 })} onConfirm={() => void start()} onBack={onClose} /> : null}
      {job.state === "running" ? <JobProgress title={title} progress={job.progress} onCancel={job.cancel} /> : null}
      {job.state === "error" && job.error ? <ErrorPanel error={job.error} onRetry={retryRun} /> : null}
      {job.state === "done" ? (
        <>
          <div className="done-head">
            <DoneBurst />
            <h3>{t("archived.many.done", { count: brought, where: group ? whereWords(group.storage) : "" })}</h3>
          </div>
          {undoId ? <UndoBar message={job.result?.summary ?? t("run.done")} onUndo={() => void doUndo()} onDismiss={() => setUndoId(null)} /> : <p className="plan-reassure">{job.result?.summary ?? t("run.done")}</p>}
          <p className="drawer-note">{t("reinstall.done.check")}</p>
          {last ? null : <p className="drawer-note">{t("archived.many.undo.note")}</p>}
          {last ? (
            <button type="button" className="btn-primary" onClick={onClose}>
              {t("common.done")}
            </button>
          ) : (
            <div className="button-row">
              <button type="button" className="btn-primary" onClick={next}>
                {t("archived.many.next", { where: whereWords(groups[step + 1].storage) })}
              </button>
              <Button onClick={onClose}>{t("common.done")}</Button>
            </div>
          )}
        </>
      ) : null}
    </Drawer>
  );
}
