// ./src/views/games/UpdateGamesView.tsx
/**
 * Update my games: what is newer in the person's game folders for the games on this card, one button, and the saved update policy. Every number on it is
 * a count of games (the tab and the sidebar badge say the same number), every empty state says why it is empty, and a finished update has a way on.
 */
import { useEffect, useState } from "react";
import { RefreshCw, Settings2 } from "lucide-react";
import { t } from "../../i18n";
import { formatBytes, relativeTime } from "../../api/format";
import { useGamesApi } from "../../api/gamesApi";
import type { Plan } from "../../api/types";
import { Button, DoneMark, EmptyState, ErrorPanel, JobProgress, PlanReview, LoadingPanel, ScreenHead, SettingRow, SettingsCard, SummaryPanel, UndoBar, useToast } from "../../components/kit";
import { useCardData, useGames, useJob } from "./GamesContext";
import { LookOnlyNote } from "./LookOnlyNote";
import { SysnandNote } from "./SysnandNote";
import { archivedPartGames, loadPolicy, planGames, policyOptions, savePolicy, updateGamesFound } from "./updatePolicy";
import type { Policy } from "./updatePolicy";

interface UpdateLinks {
  /** On your card: where an archived update is put right, and where the updated games are. */
  openCard?: () => void;
  /** In your folders: where the folders are added and looked through. */
  openLibrary?: () => void;
}

function UpdatePlanView({ openCard, openLibrary }: UpdateLinks) {
  const api = useGamesApi();
  const { card, reportUpdateCount } = useGames();
  const toast = useToast();
  const job = useJob();
  const [excluded, setExcluded] = useState<string[]>([]);
  const [policy, setPolicy] = useState<Policy>(loadPolicy);
  const [includeBig, setIncludeBig] = useState(false);
  const { data, loading, error, reload } = useCardData((id) => api.planUpdates(id, excluded, policyOptions(policy, includeBig)));
  // What the folders were last looked through for, and the games whose update the console only remembers: both explain an empty or short list.
  const folders = useCardData(() => api.libraryFolders());
  const games = useCardData((id) => api.listGames(id));
  const [undoId, setUndoId] = useState<string | null>(null);
  // What the screen last did, so the finished panel says "put back" after an Undo and not "all updated".
  const [finished, setFinished] = useState<"update" | "undo">("update");
  const plan: Plan | undefined = data?.plan;
  // The sidebar badge and the tab say how many games have something newer: the offers hold every game, whatever was left out by hand, too big or too big for the card.
  const skippedBig = data?.skippedBig ?? 0;
  const noRoom = data?.skippedNoSpace ?? { count: 0, bytes: 0 };
  const known = data ? updateGamesFound(data) : null;
  useEffect(() => {
    if (card && known !== null) reportUpdateCount(card.id, known);
  }, [card, known, reportUpdateCount]);
  const gameFolders = (folders.data?.folders ?? []).filter((f) => f.purpose === "games" && f.enabled);
  const lastLooked = folders.data?.lastScan ?? null;
  const archivedParts = games.data ? archivedPartGames(games.data) : 0;

  const setFlag = (key: keyof Policy) => {
    const next = { ...policy, [key]: !policy[key] };
    setPolicy(next);
    setIncludeBig(false);
    reload();
    savePolicy(next);
  };

  const run = async () => {
    if (!card || !plan) return;
    const outcome = await job.run((onProgress) => api.runPlan(card.id, plan.id, onProgress));
    if (outcome) {
      setFinished("update");
      setUndoId(outcome.undoId ?? null);
    }
  };

  const undo = async () => {
    if (!card || !undoId) return;
    const outcome = await job.run((onProgress) => api.undo(card.id, undoId, onProgress));
    if (outcome) {
      setFinished("undo");
      setUndoId(null);
      toast.push({ tone: "good", text: t("backups.done") });
    }
  };

  const leftOutNote =
    excluded.length > 0 ? (
      <p className="drawer-note">
        {t("update.leftOut", { count: excluded.length })}{" "}
        <button
          type="button"
          className="btn-ghost"
          onClick={() => {
            setExcluded([]);
            reload();
          }}
        >
          {t("update.putBack")}
        </button>
      </p>
    ) : null;

  const bigNote =
    skippedBig > 0 ? (
      <p className="drawer-note">
        {t("update.bigLeftOut", { count: skippedBig })}{" "}
        <button
          type="button"
          className="btn-ghost"
          onClick={() => {
            setIncludeBig(true);
            reload();
          }}
        >
          {t("update.includeBig")}
        </button>
      </p>
    ) : null;

  // Nothing is dropped silently: what does not fit is said in three parts (what happened, what is still safe, what to do), with the room it needs.
  // "Up to date" is only said when there is something to be up to date with: folders that were looked through, and nothing left out by hand.
  const emptyKind = skippedBig > 0 ? "waiting" : noRoom.count > 0 ? "noRoom" : excluded.length > 0 ? "leftOut" : folders.data && gameFolders.length === 0 ? "noFolders" : folders.data && lastLooked === null ? "notLooked" : "none";
  const emptyTitle = t(`update.${emptyKind}.title` as const);
  const emptyBody = t(`update.${emptyKind}.body` as const);
  const toFolders = emptyKind === "noFolders" || emptyKind === "notLooked" ? openLibrary : undefined;
  const noRoomNote =
    noRoom.count > 0 ? (
      <p className="drawer-note" role="status">
        {t("update.noRoom.what", { count: noRoom.count, size: formatBytes(noRoom.bytes) })} {t("update.noRoom.safe")} {t("update.noRoom.next")}
      </p>
    ) : null;

  return (
    <div className="view care-view update-view">
      <ScreenHead
        title={t("update.title")}
        subtitle={t("update.subtitle")}
        action={
          <Button icon={<RefreshCw size={16} aria-hidden="true" />} onClick={reload}>
            {t("update.check")}
          </Button>
        }
      />
      <div className="care-body">
      {error ? <ErrorPanel error={error} onRetry={reload} /> : null}
      {loading ? <LoadingPanel scene="updates" topic="updates" rows="plain" rowCount={3} /> : null}
      {job.state === "running" ? <JobProgress title={t("update.running")} progress={job.progress} onCancel={job.cancel} /> : null}
      {job.state === "error" && job.error ? <ErrorPanel error={job.error} onRetry={() => { job.reset(); void run(); }} /> : null}
      {job.state === "done" ? (
        <>
          <SummaryPanel
            mood="current"
            icon={DoneMark}
            title={t(finished === "undo" ? "update.undone" : "update.done")}
            action={
              <>
                {openCard ? (
                  <Button variant="primary" onClick={openCard}>
                    {t("update.seeGames")}
                  </Button>
                ) : null}
                <Button
                  onClick={() => {
                    job.reset();
                    reload();
                  }}
                >
                  {t("update.checkMore")}
                </Button>
              </>
            }
          />
          {undoId ? <UndoBar message={t("run.undoHint")} onUndo={() => void undo()} onDismiss={() => setUndoId(null)} /> : null}
        </>
      ) : null}
      {data && !loading && job.state === "idle" && lastLooked !== null ? <p className="care-quiet">{t("update.compared", { when: relativeTime(lastLooked) })}</p> : null}
      {data && !loading && job.state === "idle" ? (
        plan && plan.items.length > 0 ? (
          <div className="flow-body">
            <p className="subtitle">{t("update.found.games", { count: planGames(plan) })}</p>
            <PlanReview
              plan={plan}
              confirmLabel={t("update.run")}
              onConfirm={() => void run()}
              onDeselect={(ids) => {
                setExcluded((current) => [...current, ...ids]);
                reload();
              }}
            />
            {leftOutNote}
            {bigNote}
            {noRoomNote}
          </div>
        ) : (
          <>
            <EmptyState
              title={emptyTitle}
              body={emptyBody}
              action={
                toFolders ? (
                  <Button variant="primary" onClick={toFolders}>
                    {t("update.openFolders")}
                  </Button>
                ) : undefined
              }
            />
            {leftOutNote}
            {bigNote}
            {noRoomNote}
          </>
        )
      ) : null}
      {archivedParts > 0 ? (
        <div className="plan-notes archived-parts-note" role="note">
          <p>
            <strong>{t("update.archived.what", { count: archivedParts })}</strong> {t("update.archived.safe")} {t("update.archived.next")}
          </p>
          {openCard ? (
            <Button size="sm" onClick={openCard}>
              {t("update.archived.action")}
            </Button>
          ) : null}
        </div>
      ) : null}
      <SettingsCard icon={Settings2} title={t("update.policy.title")}>
        <SettingRow label={t("update.policy.extras")}>
          <input type="checkbox" aria-label={t("update.policy.extras")} checked={policy.extras} onChange={() => setFlag("extras")} />
        </SettingRow>
        <SettingRow label={t("update.policy.skipBig")}>
          <input type="checkbox" aria-label={t("update.policy.skipBig")} checked={policy.skipBig} onChange={() => setFlag("skipBig")} />
        </SettingRow>
      </SettingsCard>
      </div>
    </div>
  );
}

/** Update my games: for games the app can change it plans from the library; for games it cannot change (or a look-only card) it says why, in the engine's words. */
export function UpdateGamesView({ openCard, openLibrary }: UpdateLinks = {}) {
  const { card, cardGames } = useGames();
  if (cardGames && !cardGames.canChange) {
    const sysnand = cardGames.home === "sysnand";
    return (
      <div className="view care-view">
        <ScreenHead title={t(sysnand ? "update.sysnand.title" : "update.unknown.title")} subtitle={t(sysnand ? "update.sysnand.body" : "update.unknown.body")} />
        <SysnandNote games={cardGames} />
      </div>
    );
  }
  if (card && !card.writable) {
    return (
      <div className="view care-view">
        <ScreenHead title={t("update.title")} subtitle={t("update.subtitle")} />
        <LookOnlyNote card={card} />
      </div>
    );
  }
  return <UpdatePlanView openCard={openCard} openLibrary={openLibrary} />;
}
