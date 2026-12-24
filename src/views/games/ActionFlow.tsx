// ./src/views/games/ActionFlow.tsx
/**
 * One reusable flow for single changes: plan, review, run, then Undo (an update, an install again or a fix) or Move back (a move).
 * A move shows its four plain steps in the review (copy, permission, tidy, check). Removing is its own flow
 * (RemoveFlow): it is final and asks first. "Install again" (an archived update, extras or game) looks for exactly that part in the game
 * library (reinstall.ts) and then goes through the same review, run and check; when the library has no usable file it says so in three
 * parts with one button to the folders (ReinstallBlocked), never a silent wizard.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { t } from "../../i18n";
import { toUiError, useGamesApi } from "../../api/gamesApi";
import type { Game, Plan, StorageKind, UiError } from "../../api/types";
import { DoneBurst, Drawer, ErrorPanel, JobProgress, PlanReview, LoadingPanel, UndoBar, useToast } from "../../components/kit";
import { confirmFor } from "./actionLabels";
import { useGames, useJob } from "./GamesContext";
import { ReinstallBlocked } from "./ReinstallBlocked";
import { archivedParts, findReinstall } from "./reinstall";
import type { ReinstallBlocked as Blocked, ReinstallFound, ReinstallWhat } from "./reinstall";
import { loadPolicy, policyOptions } from "./updatePolicy";
import { updateTitle } from "./versionWords";

export type ActionRequest = { kind: "move"; game: Game; to: StorageKind } | { kind: "update"; game: Game } | { kind: "reinstall"; game: Game; what: ReinstallWhat } | { kind: "fix" };

function labelFor(request: ActionRequest): string {
  if (request.kind === "move") return request.to === "card" ? t("drawer.action.moveToCard") : t("drawer.action.moveToConsole");
  if (request.kind === "fix") return t("fix.title");
  if (request.kind === "reinstall") return t(request.what === "update" ? "drawer.archivedPart.install.update" : request.what === "extras" ? "drawer.archivedPart.install.extra" : "drawer.archived.install");
  return t("drawer.action.update");
}

/** The sentence above the plan of an install again: what the console lists, that the files are gone, and that the game itself is not touched. */
function reinstallIntro(request: Extract<ActionRequest, { kind: "reinstall" }>, found: ReinstallFound): string {
  const { game, what } = request;
  if (what === "game") return t("reinstall.intro.game", { name: game.name });
  if (what === "update") return t("reinstall.intro.update", { name: game.name, update: updateTitle(archivedParts(game, what)[0]) });
  return t("reinstall.intro.extras", { name: game.name, count: archivedParts(game, what).length - found.left });
}

export function ActionFlow({ request, onClose, onFollowUp, onOpenFolders }: { request: ActionRequest; onClose: () => void; onFollowUp?: (next: ActionRequest) => void; /** Where "Install again" sends the person when the library has no file: the Game folders. */ onOpenFolders?: () => void }) {
  const api = useGamesApi();
  const { card } = useGames();
  const toast = useToast();
  const job = useJob();
  const [plan, setPlan] = useState<Plan | null>(null);
  const [planError, setPlanError] = useState<UiError | null>(null);
  // An install again that found no usable file in the library, and what it found when it did.
  const [blocked, setBlocked] = useState<Blocked | null>(null);
  const [found, setFound] = useState<ReinstallFound | null>(null);
  const [undoId, setUndoId] = useState<string | null>(null);
  const planned = useRef(false);

  const makePlan = useCallback(() => {
    if (!card) return;
    setPlan(null);
    setPlanError(null);
    setBlocked(null);
    setFound(null);
    const make = async (): Promise<Plan | null> => {
      if (request.kind === "reinstall") {
        const result = await findReinstall(api, card.id, request.game, request.what);
        if (!result.ok) {
          setBlocked(result);
          return null;
        }
        setFound(result);
        return api.planAdd(card.id, { foundIds: result.foundIds, storage: result.storage });
      }
      if (request.kind === "move") return api.planMove(card.id, request.game.id, request.to);
      if (request.kind === "fix") return api.planFix(card.id);
      // The button in one game's panel updates that game (even a big one: the person asked for it): the plan names that game only, as the confirm button does.
      return (await api.planUpdates(card.id, [], { ...policyOptions(loadPolicy(), true), only: [request.game.id] })).plan;
    };
    make().then((made) => made && setPlan(made), (raw) => setPlanError(toUiError(raw)));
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
      {!plan && !planError && !blocked ? <LoadingPanel scene="card" size="sm" topic="plan" /> : null}
      {blocked && request.kind === "reinstall" ? <ReinstallBlocked game={request.game} what={request.what} blocked={blocked} onOpenFolders={onOpenFolders} /> : null}
      {plan && job.state === "idle" && request.kind === "reinstall" && found ? (
        <>
          <p>{reinstallIntro(request, found)}</p>
          {found.left > 0 ? <p className="drawer-note">{t("reinstall.partial", { count: found.left })}</p> : null}
        </>
      ) : null}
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
          <div className="done-head">
            <DoneBurst />
            <h3>{request.kind === "reinstall" ? t(request.what === "update" ? "reinstall.done.update" : request.what === "extras" ? "reinstall.done.extras" : "reinstall.done.game") : t("job.done")}</h3>
          </div>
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
          {request.kind === "reinstall" ? <p className="drawer-note">{t("reinstall.done.check")}</p> : null}
          <button type="button" className="btn-primary" onClick={onClose}>
            {t("common.done")}
          </button>
        </>
      ) : null}
    </Drawer>
  );
}
