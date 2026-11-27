// ./src/components/kit/JobProgress.tsx
/** Calm progress for long jobs: a sentence, a real bar, reassurance, and a safe Stop button. */
import { Check, Loader2 } from "lucide-react";
import { t } from "../../i18n";
import { percent } from "../../api/format";
import type { JobProgress as JobProgressValue } from "../../api/types";

export function JobProgress({ title, progress, steps, onCancel, reassurance = "progress.keepPlugged" }: { title: string; progress: JobProgressValue | null; steps?: string[]; onCancel?: () => void; reassurance?: "progress.keepPlugged" | "progress.canUse" }) {
  const done = progress?.done ?? 0;
  const total = progress?.total ?? 0;
  const pct = percent(done, total);
  const currentIndex = steps && progress ? Math.max(0, steps.findIndex((s) => s === progress.message)) : -1;
  return (
    <section className="job-card" aria-live="polite" aria-busy="true">
      <h2 className="job-title">{title}</h2>
      <div className="job-bar" role="progressbar" aria-label={t("progress.label")} aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct} aria-valuetext={t("a11y.progress", { percent: pct })}>
        <div className="job-bar-fill" style={{ width: `${total > 0 ? pct : 8}%` }} />
      </div>
      <p>{progress?.message ?? t("common.loading")}</p>
      {steps ? (
        <ol className="job-steps">
          {steps.map((s, i) => {
            const state = currentIndex < 0 ? "todo" : i < currentIndex ? "done" : i === currentIndex ? "doing" : "todo";
            return (
              <li className="job-step" data-state={state} key={s}>
                {state === "done" ? <Check size={16} aria-hidden="true" /> : state === "doing" ? <Loader2 size={16} aria-hidden="true" /> : <span style={{ width: 16 }} />}
                {s}
              </li>
            );
          })}
        </ol>
      ) : null}
      <p className="job-note">{t(reassurance)}</p>
      {onCancel ? (
        <div>
          <button type="button" className="btn-secondary" onClick={onCancel}>
            {t("progress.cancel")}
          </button>
          <p className="job-note">{t("progress.cancelSafe")}</p>
        </div>
      ) : null}
    </section>
  );
}
