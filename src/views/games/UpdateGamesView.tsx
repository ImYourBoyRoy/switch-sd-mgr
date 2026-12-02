// ./src/views/games/UpdateGamesView.tsx
/** Update my games: what is newer in the library, one button, and the saved update policy. */
import { useEffect, useState } from "react";
import { CircleCheck, RefreshCw, Settings2 } from "lucide-react";
import { t } from "../../i18n";
import { useGamesApi } from "../../api/gamesApi";
import type { Plan } from "../../api/types";
import { Button, EmptyState, ErrorPanel, JobProgress, PlanReview, LoadingPanel, ScreenHead, SettingRow, SettingsCard, SummaryPanel, UndoBar, useToast } from "../../components/kit";
import { useCardData, useGames, useJob } from "./GamesContext";
import { SysnandNote } from "./SysnandNote";

const POLICY_KEY = "ssm.updatePolicy";

interface Policy {
  extras: boolean;
  skipBig: boolean;
}

function loadPolicy(): Policy {
  try {
    const raw = window.localStorage.getItem(POLICY_KEY);
    if (raw) return { extras: true, skipBig: true, ...(JSON.parse(raw) as Partial<Policy>) };
  } catch {
    /* default policy */
  }
  return { extras: true, skipBig: true };
}

function UpdatePlanView() {
  const api = useGamesApi();
  const { card, reportUpdateCount } = useGames();
  const toast = useToast();
  const job = useJob();
  const [excluded, setExcluded] = useState<string[]>([]);
  const { data, loading, error, reload } = useCardData((id) => api.planUpdates(id, excluded));
  const [policy, setPolicy] = useState<Policy>(loadPolicy);
  const [undoId, setUndoId] = useState<string | null>(null);
  const plan: Plan | undefined = data?.plan;
  // The sidebar badge says how many updates this plan holds (none left out by hand: the badge counts what is there, not what was skipped).
  const known = excluded.length === 0 && plan ? plan.items.length : null;
  useEffect(() => {
    if (card && known !== null) reportUpdateCount(card.id, known);
  }, [card, known, reportUpdateCount]);

  const setFlag = (key: keyof Policy) => {
    const next = { ...policy, [key]: !policy[key] };
    setPolicy(next);
    try {
      window.localStorage.setItem(POLICY_KEY, JSON.stringify(next));
    } catch {
      /* not remembered */
    }
  };

  const run = async () => {
    if (!card || !plan) return;
    const outcome = await job.run((onProgress) => api.runPlan(card.id, plan.id, onProgress));
    if (outcome) {
      setUndoId(outcome.undoId ?? null);
    }
  };

  const undo = async () => {
    if (!card || !undoId) return;
    const outcome = await job.run((onProgress) => api.undo(card.id, undoId, onProgress));
    if (outcome) {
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
      {loading && !data ? <LoadingPanel scene="updates" topic="updates" rows="plain" rowCount={3} /> : null}
      {job.state === "running" ? <JobProgress title={t("update.running")} progress={job.progress} onCancel={job.cancel} /> : null}
      {job.state === "error" && job.error ? <ErrorPanel error={job.error} onRetry={() => { job.reset(); void run(); }} /> : null}
      {job.state === "done" ? (
        <>
          <SummaryPanel mood="current" icon={CircleCheck} title={t("update.done")} />
          {undoId ? <UndoBar message={t("run.undoHint")} onUndo={() => void undo()} onDismiss={() => setUndoId(null)} /> : null}
        </>
      ) : null}
      {data && job.state === "idle" ? (
        plan && plan.items.length > 0 ? (
          <div className="flow-body">
            <p className="subtitle">{t("update.found", { count: plan.items.length })}</p>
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
          </div>
        ) : (
          <>
            <EmptyState title={t("update.none.title")} body={t("update.none.body")} />
            {leftOutNote}
          </>
        )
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

/** Update my games: for games the app can change it plans from the library; for games in the console's own storage it says the console does that. */
export function UpdateGamesView() {
  const { cardGames } = useGames();
  if (cardGames && !cardGames.canChange) {
    return (
      <div className="view care-view">
        <ScreenHead title={t("update.sysnand.title")} subtitle={t("update.sysnand.body")} />
        <SysnandNote games={cardGames} />
      </div>
    );
  }
  return <UpdatePlanView />;
}
