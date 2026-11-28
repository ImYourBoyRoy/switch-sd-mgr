// ./src/components/kit/JobProgress.tsx
/** Calm progress for long jobs: a staged picture, a real bar, one sentence, reassurance, and a safe Stop button. */
import { t } from "../../i18n";
import type { JobProgress as JobProgressValue } from "../../api/types";
import { LiveLoader } from "./LiveLoader";
import { useSnapshotOf } from "./loaderModel";

const STEP = /^step-\d+$/;

export function JobProgress({ title, progress, steps, onCancel, reassurance = "progress.keepPlugged" }: { title: string; progress: JobProgressValue | null; steps?: string[]; onCancel?: () => void; reassurance?: "progress.keepPlugged" | "progress.canUse" }) {
  const snapshot = useSnapshotOf(progress);
  // Steps are shown as a stepper when they are known (named, or numbered by the engine); a single wait is a quiet orbit.
  const staged = Boolean(steps && steps.length > 0) || STEP.test(snapshot.stage) || snapshot.stage === "done";
  return (
    <LiveLoader
      scene={staged ? "stages" : "bar"}
      snapshot={snapshot}
      title={title}
      stages={steps}
      note={t(reassurance)}
      actions={
        onCancel ? (
          <>
            <button type="button" className="btn-secondary" onClick={onCancel}>
              {t("progress.cancel")}
            </button>
            <p className="job-note">{t("progress.cancelSafe")}</p>
          </>
        ) : null
      }
    />
  );
}
