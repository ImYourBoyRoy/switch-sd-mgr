// ./src/components/kit/StageStrip.tsx
/**
 * The progress of a change with long stages (firmware, an emuMMC, a backup or a restore): the same progress panel every job uses, with the
 * stages as its steps, the engine's own count of the current stage in the ring (bytes or files), how long it has run, about how long is left
 * when the counts allow it, and an honest line about whether this stage can be stopped. The screen decides the stage and the numbers
 * (`CareStageStrip`, `StageStrip`'s callers); this only hands them to the panel.
 */
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { JobPanel } from "./JobPanel";
import type { JobStop } from "./JobPanel";
import type { JobView } from "./jobModel";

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
  /** 0 to 1 when the engine gave counts, otherwise null (the ring waits). */
  fraction: number | null;
  /** The engine's own sentence, kept for callers that show it. */
  message: string;
  /** "3:12 so far, about 9 minutes left", or null. */
  timeText: string | null;
  /** Stop: the button and what stopping means; or why this step cannot be stopped. */
  stop: { kind: "stop"; onStop: () => void } | { kind: "none"; why: string };
  /** Extra quiet lines under the numbers (the honest hints for this stage). */
  hints?: ReactNode;
}

/** The panel's view of a stage strip: one ring segment per stage, the current one filled by the engine's count of it. */
export function stageStripView(props: Pick<StageStripProps, "stages" | "current" | "nowText" | "countText" | "fraction">): JobView {
  const { stages, current, nowText, countText, fraction } = props;
  const found = stages.findIndex((s) => s.id === current);
  const index = found < 0 ? 0 : found;
  const known = fraction !== null;
  return {
    mode: known ? "determinate" : "stepped",
    fraction: known ? (index + (fraction as number)) / stages.length : null,
    percent: known ? Math.round((fraction as number) * 100) : null,
    segments: stages.length,
    fill: index + (known ? (fraction as number) : 0),
    steps: stages.map((stage, i) => ({ label: stage.label, state: i < index ? "done" : i === index ? "doing" : "todo" })),
    stepNumber: index + 1,
    stepCount: stages.length,
    name: nowText,
    description: null,
    stats: known ? [{ id: "done", label: t("job.stat.done"), value: countText }] : [],
    finishing: false,
  };
}

export function StageStrip({ title, stages, current, nowText, countText, fraction, timeText, stop, hints }: StageStripProps) {
  const view = stageStripView({ stages, current, nowText, countText, fraction });
  const jobStop: JobStop = stop;
  return (
    <JobPanel
      title={title}
      view={view}
      note={t("progress.keepPlugged")}
      stop={jobStop}
      hints={
        <>
          {timeText ? <p className="jp-time num">{timeText}</p> : null}
          {hints}
        </>
      }
    />
  );
}
