// ./src/views/care/CareStageStrip.tsx
/**
 * The progress of a change with a big download in it (the system software): the shared stage strip with the care change's stages named in words
 * (Downloading, Checking, Placing the files and, when the system software goes into the card's emuMMC, Updating the emuMMC), the engine's real bytes
 * (or files), how long it has run, about how long is left when the counts allow it, and an honest line about whether the step can be stopped.
 * The engine decides the stage and the numbers; this only maps them to words.
 */
import { t } from "../../i18n";
import { clock, formatBytes, minutesLeft } from "../../api/format";
import type { JobProgress } from "../../api/types";
import { StageStrip } from "../../components/kit";
import type { StageDef } from "../../components/kit";
import { useStageSeconds } from "../../hooks/useStageSeconds";
import { useReachedStage } from "./useReachedStage";

export type CareStage = "download" | "check" | "place" | "system";
export const CARE_STAGES: CareStage[] = ["download", "check", "place"];
/** The stages of a plan that also writes the card's emuMMC: the card's files first, the emuMMC last. */
export const CARE_STAGES_EMUMMC: CareStage[] = ["download", "check", "place", "system"];

/**
 * The engine's stage names (and the adapter's own `step-N`) as the stages the person sees; null for a stage that says nothing about where the work
 * is. Reading the emuMMC and preparing its change happen while the files are being got and checked (nothing is written yet), so they belong to
 * "Checking"; only the writing and reading back of the emuMMC are "Updating the emuMMC".
 */
export function careStageOf(stage: string): CareStage | null {
  if (stage === "download" || stage === "step-0") return "download";
  if (stage === "prove" || stage === "unpack" || stage === "check" || stage === "prepare" || stage === "emummc_read" || stage === "emummc_prepare") return "check";
  if (stage === "emummc_write" || stage === "emummc_verify") return "system";
  if (["apply_check", "save", "write", "finish", "restore", "verify", "step-1", "step-2"].includes(stage)) return "place";
  return null;
}

/**
 * Whether the person may stop here, from the engine's stage: `stop` while files are being got and checked (the engine looks for the stop between
 * every file), `reads` while it only reads the card's emuMMC (nothing at risk, but the engine cannot be interrupted in the middle of that read),
 * `writes` once anything is going onto the card (every replaced area is saved first, but the writer is never interrupted).
 */
export function careStopState(stage: string): "stop" | "reads" | "writes" {
  if (stage === "emummc_read" || stage === "emummc_prepare") return "reads";
  if (/^(apply_check|save|write|finish|verify|restore|emummc_write|emummc_verify|step-[1-9])/.test(stage)) return "writes";
  return "stop";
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

/** "3:12 so far, about 9 minutes left": the clock of the stage, and a guess only when the engine's counts allow one. */
export function timeLine(seconds: number, fraction: number | null): string {
  const left = minutesLeft(seconds, fraction);
  const so = t("care.stage.time", { time: clock(seconds) });
  if (left === null) return so;
  return `${so} ${left === 0 ? t("care.stage.left.soon") : t("care.stage.left", { count: left })}`;
}

export function CareStageStrip({ progress, title, onCancel, emummc = false }: { progress: JobProgress | null; title: string; onCancel?: () => void; /** The system software goes into the card's emuMMC: a fourth stage, and honest hints about the reads. */ emummc?: boolean }) {
  const stages = emummc ? CARE_STAGES_EMUMMC : CARE_STAGES;
  const named = progress ? careStageOf(progress.stage) : null;
  // The strip never goes back a stage: an event that names no stage keeps the furthest one reached.
  const current = useReachedStage(named, stages);
  const { fraction, text } = stageProgress(current, progress);
  const clockSeconds = useStageSeconds(current);
  const message = progress?.message || t("care.stage.waiting");
  const engineStage = progress?.stage ?? "";
  const stopState = careStopState(engineStage);
  const defs: StageDef[] = stages.map((stage) => ({ id: stage, label: t(`care.stage.${stage}`) }));
  const hints =
    current === "check" && emummc ? <p className="job-note">{t("care.stage.hint.emummcRead")}</p> : current === "system" ? <p className="job-note">{t("care.stage.hint.emummcWrite")}</p> : null;
  return (
    <StageStrip
      title={title}
      stages={defs}
      current={current}
      nowText={current === "system" ? t("care.stage.title.system") : engineStage === "emummc_read" || engineStage === "emummc_prepare" ? t("care.stage.title.emummcRead") : t("care.stage.title", { stage: t(`care.stage.${current}`) })}
      countText={text}
      fraction={fraction}
      message={message}
      timeText={timeLine(clockSeconds.stage, fraction)}
      hints={hints}
      stop={stopState === "stop" && onCancel ? { kind: "stop", onStop: onCancel } : { kind: "none", why: t(stopState === "writes" ? "care.stage.nostop.writes" : stopState === "reads" ? "care.stage.nostop.reads" : "care.stage.nostop.here") }}
    />
  );
}
