// ./src/views/LoaderJobDemos.tsx
/**
 * The long-job progress panel in every shape the engine can feed it, played with made-up events for the loader gallery: real byte counts across
 * three steps, numbered steps only (what a game change sends today, so the ring shows steps and no percentage), one count with no steps
 * (a backup), nothing yet (waiting) and the finished ring. It reads and changes nothing.
 */
import { useEffect, useMemo, useState } from "react";
import { t } from "../i18n";
import type { JobProgress } from "../api/types";
import { JobPanel, JobProgress as JobProgressView, jobView, startTrack } from "../components/kit";

export type JobDemoKind = "bytes" | "steps" | "single" | "waiting";
export const JOB_DEMO_STEP_MS = 400;
const STEP_TICKS = 24;
const HOLD_TICKS = 6;
const GB = 1_000_000_000;

/** The event after `tick` beats of a demo, or null (nothing sent yet). */
export function jobDemoEvent(kind: JobDemoKind, tick: number): JobProgress | null {
  if (kind === "waiting") return null;
  if (kind === "single") {
    const total = 31 * GB;
    return { stage: "backup_copy", message: t("loader.gallery.job.single"), done: Math.min(total, Math.round((tick / (STEP_TICKS * 3)) * total)), total };
  }
  const names = [t("run.step.build"), t("run.step.apply"), t("run.step.check")];
  const index = Math.min(2, Math.floor(tick / STEP_TICKS));
  const within = tick % STEP_TICKS;
  if (within === 0) return { stage: `step-${index}`, message: names[index], done: index, total: 3 };
  if (kind === "steps") return { stage: "write", message: "writing content and records", done: index, total: 3 };
  const total = 4 * GB;
  return index === 2 ? { stage: "verify", message: names[2], done: index, total: 3 } : { stage: index === 0 ? "download" : "write", message: names[index], done: index, total: 3, found: { bytes: Math.round((within / STEP_TICKS) * total), bytes_total: total } };
}

/** A demo that plays again and again: the events, a short hold on the last one, then nothing (a new job). */
export function useJobDemo(kind: JobDemoKind, replay: number): JobProgress | null {
  const [tick, setTick] = useState(0);
  const length = STEP_TICKS * 3;
  useEffect(() => {
    setTick(0);
    const id = window.setInterval(() => setTick((n) => (n + 1) % (length + HOLD_TICKS)), JOB_DEMO_STEP_MS);
    return () => window.clearInterval(id);
  }, [kind, replay, length]);
  return useMemo(() => (tick >= length + HOLD_TICKS - 1 ? null : tick >= length ? jobDemoEvent(kind, length - 1) : jobDemoEvent(kind, tick)), [kind, tick, length]);
}

export function JobDemo({ kind, title, replay, steps }: { kind: JobDemoKind; title: string; replay: number; steps?: string[] }) {
  const progress = useJobDemo(kind, replay);
  return <JobProgressView title={title} progress={progress} steps={steps} onCancel={() => undefined} />;
}

/** The finished ring and its words, still. */
export function JobDemoDone({ title }: { title: string }) {
  const track = useMemo(() => startTrack(0), []);
  const view = jobView({ ...track, stepIndex: 3, stepTotal: 3, stepNames: { 0: t("run.step.build"), 1: t("run.step.apply"), 2: t("run.step.check") } }, { elapsed: 94 });
  return <JobPanel title={title} view={view} state="done" doneText={t("job.done")} />;
}
