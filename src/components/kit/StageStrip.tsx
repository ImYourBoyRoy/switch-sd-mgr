// ./src/components/kit/StageStrip.tsx
/**
 * The progress of a change with long steps (system software, an emuMMC): one slim strip that names the stage in words, shows the engine's real
 * numbers with one bar, lists the stages so the person always knows where they are, says how long it has been and, when the engine's counts allow
 * it, about how long is left, and says plainly whether this step can be stopped. The engine decides the stage and the numbers; this only draws
 * them. No motion of its own: the bar reuses the loading strip's, which is still under reduced motion.
 */
import { useId } from "react";
import type { ReactNode } from "react";
import { Check } from "lucide-react";
import { t } from "../../i18n";
import { useLoaderAttrs } from "./loaderModel";

export interface StageDef {
  id: string;
  label: string;
}

export interface StageStripProps {
  title: string;
  stages: StageDef[];
  /** The id of the stage the work is in. */
  current: string;
  /** The sentence for the stage ("Comparing the card with the backup"). */
  nowText: string;
  /** The count beside it ("12.4 GB of 31.3 GB"). */
  countText: string;
  /** 0 to 1 when the engine gave counts, otherwise null (the bar waits). */
  fraction: number | null;
  /** The engine's own sentence, for the screen reader and as the quiet line. */
  message: string;
  /** "3:12 so far, about 9 minutes left", or null. */
  timeText: string | null;
  /** Stop: the button and what stopping means; or why this step cannot be stopped. */
  stop: { kind: "stop"; onStop: () => void } | { kind: "none"; why: string };
  /** Extra quiet lines under the bar (the honest hints for this stage). */
  hints?: ReactNode;
}

export function StageStrip({ title, stages, current, nowText, countText, fraction, message, timeText, stop, hints }: StageStripProps) {
  const titleId = useId();
  const attrs = useLoaderAttrs();
  const index = stages.findIndex((s) => s.id === current);
  const percent = fraction === null ? null : Math.round(fraction * 100);
  return (
    <section className="loading-strip care-stages" data-state="working" aria-busy="true" aria-labelledby={titleId} {...attrs}>
      <h3 className="care-stages-title" id={titleId}>
        {title}
      </h3>
      <ol className="care-stage-list" aria-label={t("care.stage.steps")}>
        {stages.map((stage, i) => {
          const state = i < index ? "done" : i === index ? "current" : "todo";
          return (
            <li key={stage.id} data-state={state} aria-current={state === "current" ? "step" : undefined}>
              {state === "done" ? <Check size={14} strokeWidth={2.5} aria-hidden="true" /> : <span className="care-stage-dot" aria-hidden="true" />}
              {stage.label}
            </li>
          );
        })}
      </ol>
      <p className="care-stage-now">
        <strong>{nowText}</strong> <span className="num care-stage-count">{countText}</span>
      </p>
      <div className="ls-meter" role="progressbar" aria-labelledby={titleId} aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent ?? undefined} aria-valuetext={percent !== null ? t("a11y.progress", { percent }) : message} data-determinate={fraction !== null ? "true" : "false"}>
        <span className="ls-meter-fill" style={fraction !== null ? { transform: `scaleX(${fraction})` } : undefined} />
      </div>
      {timeText ? <p className="job-note num care-stage-time">{timeText}</p> : null}
      {hints}
      <p className="job-note">{t("progress.keepPlugged")}</p>
      {stop.kind === "stop" ? (
        <div className="care-stage-actions">
          <button type="button" className="btn-secondary" onClick={stop.onStop}>
            {t("progress.cancel")}
          </button>
          <p className="job-note">{t("progress.cancelSafe")}</p>
        </div>
      ) : (
        <p className="job-note care-stage-nostop">{stop.why}</p>
      )}
      <p className="sr-only" role="status" aria-live="polite">
        {`${nowText}. ${message}`}
      </p>
    </section>
  );
}
