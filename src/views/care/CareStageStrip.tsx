// ./src/views/care/CareStageStrip.tsx
/**
 * The progress of a change with a big download in it (the system software): one slim strip that names the stage in words (Downloading, Checking,
 * Placing), shows the engine's real bytes (or files) with one bar, and lists the three stages so the person always knows where they are. The
 * engine decides the stage and the numbers; this only draws them. No motion of its own: the bar reuses the loading strip's, which is still
 * under reduced motion.
 */
import { useEffect, useId, useState } from "react";
import { Check } from "lucide-react";
import { t } from "../../i18n";
import { formatBytes } from "../../api/format";
import type { JobProgress } from "../../api/types";
import { useLoaderAttrs } from "../../components/kit";

export type CareStage = "download" | "check" | "place";
export const CARE_STAGES: CareStage[] = ["download", "check", "place"];

/** The engine's stage names (and the adapter's own `step-N`) as the three stages the person sees; null for a stage that says nothing about where the work is. */
export function careStageOf(stage: string): CareStage | null {
  if (stage === "download" || stage === "step-0") return "download";
  if (stage === "prove" || stage === "unpack" || stage === "check" || stage === "prepare") return "check";
  if (["save", "write", "finish", "restore", "verify", "step-1", "step-2"].includes(stage)) return "place";
  return null;
}

/** How far the current stage is (0 to 1) and the words for it, from the engine's counts: bytes while downloading and checking, files while placing. */
export function stageProgress(stage: CareStage, progress: JobProgress | null): { fraction: number | null; text: string } {
  const found = progress?.found ?? {};
  if (stage !== "place" && typeof found.bytes === "number" && typeof found.bytes_total === "number" && found.bytes_total > 0) {
    const done = Math.min(found.bytes, found.bytes_total);
    return { fraction: done / found.bytes_total, text: t("care.stage.bytes", { done: formatBytes(done), total: formatBytes(found.bytes_total) }) };
  }
  if (stage === "place" && typeof found.files === "number" && typeof found.files_total === "number" && found.files_total > 0) {
    const done = Math.min(found.files, found.files_total);
    return { fraction: done / found.files_total, text: t("care.stage.files", { done, total: found.files_total }) };
  }
  return { fraction: null, text: t("care.stage.waiting") };
}

export function CareStageStrip({ progress, title, onCancel }: { progress: JobProgress | null; title: string; onCancel?: () => void }) {
  const titleId = useId();
  const attrs = useLoaderAttrs();
  // The strip never goes back a stage: an event that names no stage keeps the furthest one reached.
  const [reached, setReached] = useState<CareStage>("download");
  const named = progress ? careStageOf(progress.stage) : null;
  const ahead = named !== null && CARE_STAGES.indexOf(named) > CARE_STAGES.indexOf(reached);
  useEffect(() => {
    if (named !== null && ahead) setReached(named);
  }, [named, ahead]);
  const current = ahead && named !== null ? named : reached;
  const { fraction, text } = stageProgress(current, progress);
  const percent = fraction === null ? null : Math.round(fraction * 100);
  const label = t(`care.stage.${current}`);
  const message = progress?.message || t("care.stage.waiting");
  return (
    <section className="loading-strip care-stages" data-state="working" aria-busy="true" aria-labelledby={titleId} {...attrs}>
      <h3 className="care-stages-title" id={titleId}>
        {title}
      </h3>
      <ol className="care-stage-list" aria-label={t("care.stage.steps")}>
        {CARE_STAGES.map((stage) => {
          const state = CARE_STAGES.indexOf(stage) < CARE_STAGES.indexOf(current) ? "done" : stage === current ? "current" : "todo";
          return (
            <li key={stage} data-state={state} aria-current={state === "current" ? "step" : undefined}>
              {state === "done" ? <Check size={14} strokeWidth={2.5} aria-hidden="true" /> : <span className="care-stage-dot" aria-hidden="true" />}
              {t(`care.stage.${stage}`)}
            </li>
          );
        })}
      </ol>
      <p className="care-stage-now">
        <strong>{t("care.stage.title", { stage: label })}</strong> <span className="num care-stage-count">{text}</span>
      </p>
      <div className="ls-meter" role="progressbar" aria-labelledby={titleId} aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent ?? undefined} aria-valuetext={percent !== null ? t("a11y.progress", { percent }) : message} data-determinate={fraction !== null ? "true" : "false"}>
        <span className="ls-meter-fill" style={fraction !== null ? { transform: `scaleX(${fraction})` } : undefined} />
      </div>
      <p className="job-note">{t("progress.keepPlugged")}</p>
      {onCancel ? (
        <div className="care-stage-actions">
          <button type="button" className="btn-secondary" onClick={onCancel}>
            {t("progress.cancel")}
          </button>
          <p className="job-note">{t("progress.cancelSafe")}</p>
        </div>
      ) : null}
      <p className="sr-only" role="status" aria-live="polite">
        {`${label}. ${message}`}
      </p>
    </section>
  );
}
