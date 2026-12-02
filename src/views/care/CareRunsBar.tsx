// ./src/views/care/CareRunsBar.tsx
/**
 * What the card's earlier changes leave behind, said at the top of My SD: a change that can still be undone (until the console uses the card), and
 * a change that was stopped before it finished (a power cut, a crash) with the two ways out: finish it from its own plan, or put the card back.
 * Read-only until a button is pressed; the engine decides whether either is still possible.
 */
import { useEffect, useState } from "react";
import { AlertTriangle } from "lucide-react";
import { t } from "../../i18n";
import { useGamesApi } from "../../api/gamesApi";
import type { CareRuns } from "../../api/careTypes";
import { UndoBar } from "../../components/kit";
import { ageText } from "./careModel";

export function CareRunsBar({ cardRef, version, onUndo, onFinish }: { cardRef: string | null; version: number; onUndo: (runId: string) => void; onFinish: (planHash: string) => void }) {
  const api = useGamesApi();
  const [runs, setRuns] = useState<CareRuns | null>(null);
  const [dismissed, setDismissed] = useState<string | null>(null);
  useEffect(() => {
    if (!cardRef) return;
    let current = true;
    api.careRuns(cardRef).then(
      (found) => current && setRuns(found),
      () => current && setRuns(null),
    );
    return () => {
      current = false;
    };
  }, [api, cardRef, version]);
  if (!runs) return null;
  const stopped = runs.unfinished[0];
  if (stopped) {
    return (
      <section className="care-runs" data-tone="warn" role="alert" aria-labelledby="care-runs-stopped">
        <AlertTriangle size={18} aria-hidden="true" />
        <div className="care-runs-copy">
          <h3 id="care-runs-stopped">{t("care.runs.unfinished")}</h3>
          <p>{t("care.runs.unfinished.detail")}</p>
        </div>
        <div className="care-runs-actions">
          <button type="button" className="btn-primary" onClick={() => onFinish(stopped.plan_hash)}>
            {t("care.runs.finish")}
          </button>
          <button type="button" className="btn-secondary" onClick={() => onUndo(stopped.run)}>
            {t("care.runs.putBack")}
          </button>
        </div>
      </section>
    );
  }
  const latest = runs.runs.find((r) => r.can_undo && r.state === "applied");
  if (!latest || dismissed === latest.run) return null;
  const seconds = latest.finished_at ? Math.max(0, (Date.now() - Date.parse(latest.finished_at)) / 1000) : null;
  // A run that also updated the card's emuMMC says so, and its Undo puts the emuMMC back first and then the files.
  const system = latest.system_software ?? null;
  const when = seconds === null ? "" : ageText(seconds);
  return (
    <div className="care-runs-undo" data-system={system ?? undefined}>
      <UndoBar message={system === "applied" || system === "writing" ? t("care.runs.undo.system", { when, version: latest.system_software_target ?? "" }) : t("care.runs.undo", { when })} onUndo={() => onUndo(latest.run)} onDismiss={() => setDismissed(latest.run)} />
      {system === "writing" ? (
        <p className="job-note" role="alert">
          {t("care.runs.system.writing")}
        </p>
      ) : null}
      {system === "not_changed" ? <p className="job-note">{t("care.runs.system.notChanged")}</p> : null}
      <p className="job-note">{t(system === "applied" ? "care.runs.undo.system.kept" : "care.runs.undo.kept")}</p>
    </div>
  );
}
