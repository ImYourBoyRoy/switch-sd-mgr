// ./src/views/boot/BootRunsBar.tsx
/**
 * The last change of the boot menu, kept in sight until the console uses the card: an Undo that puts the menu file back exactly. A change that was stopped
 * before it finished (a power cut) offers the same way out. Read-only until a button is pressed; the engine decides whether an undo is still possible.
 */
import { useEffect, useState } from "react";
import { AlertTriangle } from "lucide-react";
import { t } from "../../i18n";
import { useGamesApi } from "../../api/gamesApi";
import type { CareRuns } from "../../api/careTypes";
import { Button, UndoBar } from "../../components/kit";

const isBoot = (planHash: string) => planHash.startsWith("boot-");

export function BootRunsBar({ cardRef, version, onUndo }: { cardRef: string | null; version: number; onUndo: (runId: string) => void }) {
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
  const stopped = runs.unfinished.find((u) => isBoot(u.plan_hash));
  if (stopped) {
    return (
      <section className="care-runs" data-tone="warn" role="alert" aria-labelledby="boot-runs-stopped">
        <AlertTriangle size={18} aria-hidden="true" />
        <div className="care-runs-copy">
          <h3 id="boot-runs-stopped">{t("boot.runs.stopped")}</h3>
          <p>{t("boot.runs.stopped.detail")}</p>
        </div>
        <div className="care-runs-actions">
          <Button variant="primary" onClick={() => onUndo(stopped.run)}>
            {t("care.runs.putBack")}
          </Button>
        </div>
      </section>
    );
  }
  const latest = runs.runs.find((r) => isBoot(r.plan_hash) && r.can_undo && r.state === "applied");
  if (!latest || dismissed === latest.run) return null;
  return (
    <div className="care-runs-undo">
      <UndoBar message={t("boot.runs.undo")} onUndo={() => onUndo(latest.run)} onDismiss={() => setDismissed(latest.run)} />
      <p className="job-note">{t("boot.runs.undo.kept")}</p>
    </div>
  );
}
