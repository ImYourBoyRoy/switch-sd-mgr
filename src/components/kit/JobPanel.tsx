// ./src/components/kit/JobPanel.tsx
/**
 * The one progress panel of every long job (install, add, update, move, remove, repair, firmware, backup, restore): a large ring with the
 * percentage (or the step, or the time so far) in its centre, the plain name of what is happening and one line more, the steps with a check
 * for each finished one, the real numbers (bytes, speed, time left, time so far), a calm "keep the card plugged in" and an equal-sized Stop.
 * It only draws a `JobView` (`jobModel.ts`); every number in it came from the engine, and with none it says it is waiting.
 */
import { useId } from "react";
import type { ReactNode } from "react";
import { Check, Plug } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { useLoaderAttrs } from "./loaderModel";
import { useJobAnnouncement, useSmoothFraction } from "./jobModel";
import type { JobView } from "./jobModel";
import { ProgressRing } from "./ProgressRing";

export type JobStop = { kind: "stop"; onStop: () => void } | { kind: "none"; why: string };

export interface JobPanelProps {
  title: string;
  view: JobView;
  /** `done` is the finished ring with its check burst (a calm ending that stays until the screen moves on). */
  state?: "working" | "done";
  doneText?: string;
  /** "Keep the card plugged in." or "You can keep using the app." */
  note?: string;
  stop?: JobStop;
  /** Extra quiet lines under the numbers. */
  hints?: ReactNode;
  className?: string;
}

function Centre({ view, percent }: { view: JobView; percent: number | null }) {
  if (percent !== null) {
    return (
      <>
        <span className="jp-big">
          <b className="num">{percent}</b>
          <small>%</small>
        </span>
        {view.stepNumber !== null && view.stepCount !== null && view.stepCount > 1 ? <span className="jp-cap">{t("job.ring.step", { number: view.stepNumber, total: view.stepCount })}</span> : null}
      </>
    );
  }
  if (view.mode === "stepped" && view.stepNumber !== null && view.stepCount !== null) {
    return (
      <>
        <span className="jp-big">
          <b className="num">{view.stepNumber}</b>
          <small>{t("job.ring.of", { total: view.stepCount })}</small>
        </span>
        <span className="jp-cap">{t("job.ring.steps")}</span>
      </>
    );
  }
  const elapsed = view.stats.find((s) => s.id === "elapsed");
  return (
    <>
      <span className="jp-big">
        <b className="num">{elapsed?.value ?? "0:00"}</b>
      </span>
      <span className="jp-cap">{t("job.ring.sofar")}</span>
    </>
  );
}

export function JobPanel({ title, view, state = "working", doneText, note, stop, hints, className }: JobPanelProps) {
  const titleId = useId();
  const attrs = useLoaderAttrs();
  const still = attrs["data-motion"] === "still" || attrs["data-paused"] === "true";
  const done = state === "done";
  const ringTarget = view.mode === "waiting" ? null : view.fill / view.segments;
  const ring = useSmoothFraction(ringTarget, still);
  const shownFill = ring === null ? 0 : ring * view.segments;
  const shownPercent = useSmoothFraction(view.percent === null ? null : view.percent / 100, still);
  const percent = shownPercent === null ? null : Math.min(view.percent ?? 100, Math.round(shownPercent * 100));
  const spoken = useJobAnnouncement(view.percent, view.stepNumber, view.stepCount, view.name);
  const valueText = view.percent !== null ? t("a11y.progress", { percent: view.percent }) : view.stepNumber !== null && view.stepCount !== null ? t("job.ring.step", { number: view.stepNumber, total: view.stepCount }) : view.name;
  return (
    <section className={className ? `job-panel ${className}` : "job-panel"} data-mode={view.mode} data-state={state} aria-busy={!done} aria-labelledby={titleId} {...attrs}>
      <div className="jp-main">
        <ProgressRing segments={view.segments} fill={shownFill} mode={view.mode} state={state} labelledBy={titleId} valueNow={done ? 100 : view.percent} valueText={done ? t("a11y.progress", { percent: 100 }) : valueText}>
          <Centre view={view} percent={percent} />
        </ProgressRing>
        <div className="jp-body">
          <h2 className="jp-title" id={titleId}>
            {title}
          </h2>
          <p className="jp-name" key={done ? "done" : view.name}>
            {done ? (doneText ?? t("job.done")) : view.name}
          </p>
          {!done && view.description ? <p className="jp-desc">{view.description}</p> : null}
          {view.steps.length > 0 ? (
            <ol className="jp-steps" aria-label={t("loader.stages.label")}>
              {view.steps.map((step, i) => {
                const state2 = done ? "done" : step.state;
                return (
                  <li key={`${i}-${step.label}`} className="jp-step" data-state={state2 === "doing" ? "current" : state2} aria-current={state2 === "doing" ? "step" : undefined}>
                    <span className="jp-mark" aria-hidden="true">
                      {state2 === "done" ? <Check size={13} strokeWidth={3} /> : null}
                    </span>
                    <span className="jp-step-label">
                      {step.label}
                      <span className="sr-only"> ({t(`loader.stage.${state2}` as StringKey)})</span>
                    </span>
                  </li>
                );
              })}
            </ol>
          ) : null}
          {!done && view.stats.length > 0 ? (
            <dl className="jp-stats">
              {view.stats.map((stat) => (
                <div key={stat.id} className="jp-stat" data-id={stat.id}>
                  <dt>{stat.label}</dt>
                  <dd className="num">{stat.value}</dd>
                </div>
              ))}
            </dl>
          ) : null}
          {!done ? hints : null}
        </div>
      </div>
      {!done && (note || stop) ? (
        <div className="jp-foot">
          <div className="jp-reassure">
            {note ? (
              <p className="jp-note">
                <Plug size={16} aria-hidden="true" />
                {note}
              </p>
            ) : null}
            {stop?.kind === "stop" ? <p className="jp-safe">{t("progress.cancelSafe")}</p> : null}
            {stop?.kind === "none" ? <p className="jp-safe">{stop.why}</p> : null}
          </div>
          {stop?.kind === "stop" ? (
            <button type="button" className="btn-secondary" onClick={stop.onStop}>
              {t("progress.cancel")}
            </button>
          ) : null}
        </div>
      ) : null}
      <p className="sr-only" role="status" aria-live="polite">
        {done ? (doneText ?? t("job.announce.done")) : spoken}
      </p>
    </section>
  );
}
