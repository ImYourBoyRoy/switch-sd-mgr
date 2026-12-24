// ./src/components/kit/jobModel.ts
/**
 * What the progress panel of a long job knows, and says, from the engine's real events. Pure functions (tested without a browser) plus two small
 * hooks (the folded track of a job, a smoothed number). Nothing here draws anything and nothing is invented:
 *
 * - `determinate`: the engine sent counts (bytes, files or done and total), so there is a real percentage;
 * - `stepped`: only the adapter's numbered steps are known ("step 2 of 3"), so the ring shows the finished steps and a calm moving
 *   current one, never a percentage;
 * - `waiting`: nothing is known yet, so the panel says so and shows the time so far.
 *
 * Speed and time left are worked out from the real byte counts as they arrive (never from a guess about the work itself).
 */
import { useEffect, useRef, useState } from "react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { clock, formatBytes } from "../../api/format";
import type { JobProgress } from "../../api/types";

export type JobUnit = "bytes" | "files" | "items";

export interface JobSub {
  done: number;
  total: number;
  unit: JobUnit;
}

export interface JobTrack {
  startedAt: number;
  /** The adapter's numbered steps (`step-N`): where the work is, how many there are, and the sentence of each one seen so far. */
  stepIndex: number | null;
  stepTotal: number | null;
  stepNames: Record<number, string>;
  stage: string;
  message: string;
  /** Counts the engine reported for the current stage or step. */
  sub: JobSub | null;
  /** The recent `sub.done` values with the time they arrived, for the speed. */
  samples: Array<{ at: number; done: number }>;
}

/** Engine stages whose `done` and `total` are bytes (docs/API_SURFACE.md: the backups, the restore and the downloads). */
export const BYTE_STAGES: ReadonlySet<string> = new Set(["backup_copy", "backup_verify", "backup_record", "compare", "restore_write", "restore_verify", "download", "prove"]);

const STEP = /^step-(\d+)$/;
const WINDOW_MS = 15_000;

export function startTrack(now: number): JobTrack {
  return { startedAt: now, stepIndex: null, stepTotal: null, stepNames: {}, stage: "", message: "", sub: null, samples: [] };
}

/** The counts one event carries: bytes or files in `found`, otherwise (outside numbered steps) `done` and `total`. */
export function subOf(event: JobProgress, stepped: boolean): JobSub | null {
  const found = event.found ?? {};
  if (typeof found.bytes === "number" && typeof found.bytes_total === "number" && found.bytes_total > 0) return { done: Math.min(found.bytes, found.bytes_total), total: found.bytes_total, unit: "bytes" };
  if (typeof found.files === "number" && typeof found.files_total === "number" && found.files_total > 0) return { done: Math.min(found.files, found.files_total), total: found.files_total, unit: "files" };
  if (!stepped && typeof event.done === "number" && typeof event.total === "number" && event.total > 0) return { done: Math.min(event.done, event.total), total: event.total, unit: BYTE_STAGES.has(event.stage) ? "bytes" : "items" };
  return null;
}

/** Folds one progress event into the track. A new numbered step clears the counts of the one before; counts the engine stops sending are dropped at the next stage. */
export function foldJob(previous: JobTrack | null, event: JobProgress, now: number): JobTrack {
  const base = previous ?? startTrack(now);
  const match = STEP.exec(event.stage);
  if (match) {
    const index = Number(match[1]);
    const changed = index !== base.stepIndex;
    // The adapter keeps only `found` of an engine event inside a step (its own done and total are the step counters), so counts arrive as found.bytes or found.files.
    const fresh = subOf(event, true);
    const kept = changed ? null : base.sub;
    const sub = fresh ?? kept;
    const samples = !sub ? [] : fresh ? [...(changed ? [] : base.samples).filter((x) => now - x.at <= WINDOW_MS && x.done <= sub.done), { at: now, done: sub.done }] : base.samples;
    return {
      ...base,
      stepIndex: index,
      stepTotal: typeof event.total === "number" && event.total > 0 ? event.total : base.stepTotal,
      stepNames: event.message ? { ...base.stepNames, [index]: event.message } : base.stepNames,
      stage: event.stage,
      message: event.message || base.message,
      sub,
      samples,
    };
  }
  const stepped = base.stepIndex !== null;
  const fresh = subOf(event, stepped);
  const sub = fresh ?? (event.stage === base.stage ? base.sub : null);
  const samples = !sub ? [] : fresh ? [...base.samples.filter((s) => now - s.at <= WINDOW_MS && s.done <= sub.done), { at: now, done: sub.done }] : base.samples;
  return { ...base, stage: event.stage, message: event.message || base.message, sub, samples };
}

/** Units per second over the recent samples, or null until there are two that are far enough apart to mean something. */
export function speedOf(samples: JobTrack["samples"]): number | null {
  if (samples.length < 2) return null;
  const first = samples[0];
  const last = samples[samples.length - 1];
  const span = (last.at - first.at) / 1000;
  if (span < 1.5 || last.done <= first.done) return null;
  return (last.done - first.done) / span;
}

/** The sentence for the time left, or null while the numbers cannot be trusted (under 3 percent, or under 4 seconds of samples). Rounded up, so it never promises too much. */
export function timeLeftText(secondsLeft: number | null): string | null {
  if (secondsLeft === null || !Number.isFinite(secondsLeft) || secondsLeft < 0) return null;
  if (secondsLeft < 10) return t("job.left.soon");
  if (secondsLeft < 50) return t("job.left.seconds", { count: Math.ceil(secondsLeft / 5) * 5 });
  if (secondsLeft < 90) return t("job.left.minute");
  return t("job.left.minutes", { count: Math.ceil(secondsLeft / 60) });
}

/** Short names for the adapter's own step sentences (`run.step.build` and so on), so the ring can say "Write" and the line under it the full sentence. */
const SHORT: Array<[StringKey, StringKey]> = [
  ["run.step.build", "job.name.prepare"],
  ["run.step.apply", "job.name.write"],
  ["run.step.check", "job.name.check"],
  ["remove.step.export", "job.name.copies"],
  ["remove.step.build", "job.name.prepare"],
  ["remove.step.finish", "job.name.tidy"],
  ["move.step.copy.card", "job.name.copy"],
  ["move.step.copy.console", "job.name.copy"],
  ["move.step.permission", "job.name.permission"],
  ["move.step.tidy", "job.name.tidy"],
  ["move.step.check", "job.name.check"],
  ["undo.step.restore", "job.name.restore"],
  ["queue.running", "job.name.queue"],
];

/** The short name of a step sentence the adapter sent, or null when the sentence is already a name. */
export function shortNameOf(sentence: string): string | null {
  for (const [sentenceKey, nameKey] of SHORT) if (t(sentenceKey) === sentence) return t(nameKey);
  return null;
}

/** The steps the adapter always takes for a kind of job, in order, so the list can name the steps that have not started yet. Matched by the first step it announced and the number of steps. */
const SEQUENCES: StringKey[][] = [
  ["run.step.build", "run.step.apply", "run.step.check"],
  ["remove.step.build", "run.step.apply", "remove.step.finish", "run.step.check"],
  ["remove.step.export", "run.step.apply", "remove.step.finish", "run.step.check"],
  ["move.step.copy.card", "move.step.permission", "move.step.tidy", "move.step.check"],
  ["move.step.copy.console", "move.step.permission", "move.step.tidy", "move.step.check"],
];

/** The sentences of the steps still to come for a job whose first step and length are known, or null. */
export function plannedSentences(track: JobTrack, count: number): string[] | null {
  const first = track.stepNames[0];
  if (!first) return null;
  const match = SEQUENCES.find((sequence) => sequence.length === count && t(sequence[0]) === first);
  return match ? match.map((key) => t(key)) : null;
}

export interface JobStep {
  label: string;
  state: "done" | "doing" | "todo";
}

export interface JobStat {
  id: "done" | "speed" | "left" | "elapsed";
  label: string;
  value: string;
}

export interface JobView {
  mode: "determinate" | "stepped" | "waiting";
  /** 0 to 1 over the whole job when it is known (steps plus the counts of the current one), otherwise null. */
  fraction: number | null;
  percent: number | null;
  /** The ring: how many segments (one per step, or 1) and how much of them is full (in segments, 0 to `segments`). */
  segments: number;
  fill: number;
  steps: JobStep[];
  stepNumber: number | null;
  stepCount: number | null;
  /** The plain name of what is happening and one line that says more; both from the app's own words. */
  name: string;
  description: string | null;
  stats: JobStat[];
  /** Every step is done but the job has not said it is finished (the last check or the clean-up). */
  finishing: boolean;
}

export interface JobViewOptions {
  /** Names for the steps (the caller's own words); otherwise the sentences the adapter sent. */
  steps?: string[];
  /** Seconds since the job started (the screen's clock). */
  elapsed: number;
}

function stepLabels(track: JobTrack, count: number, given?: string[]): Array<{ label: string; sentence: string | null }> {
  const planned = plannedSentences(track, count);
  return Array.from({ length: count }, (_, i) => {
    const sentence = track.stepNames[i] ?? planned?.[i] ?? null;
    if (given && given[i]) return { label: given[i], sentence: null };
    if (sentence) {
      const short = shortNameOf(sentence);
      return { label: short ?? sentence, sentence: short ? sentence : null };
    }
    return { label: t("progress.step", { done: i + 1, total: count }), sentence: null };
  });
}

function statFor(sub: JobSub): string {
  if (sub.unit === "bytes") return t("job.stat.bytes", { done: formatBytes(sub.done), total: formatBytes(sub.total) });
  if (sub.unit === "files") return t("job.stat.files", { done: sub.done, total: sub.total });
  return t("job.stat.items", { done: sub.done, total: sub.total });
}

/** The whole picture of a job for the panel, from its track. A `null` track is a job that has not said anything yet. */
export function jobView(track: JobTrack | null, options: JobViewOptions): JobView {
  const elapsedStat: JobStat = { id: "elapsed", label: t("job.stat.elapsed"), value: clock(options.elapsed) };
  const total = track?.stepTotal ?? null;
  const stepped = track !== null && track.stepIndex !== null && total !== null && total >= 1;
  const sub = track?.sub ?? null;
  const subFraction = sub ? Math.min(1, Math.max(0, sub.done / sub.total)) : null;
  const speed = track ? speedOf(track.samples) : null;
  const stats: JobStat[] = [];

  if (!track || (!stepped && !sub)) {
    // Nothing is known: say what the engine said (outside numbered steps) and show the time so far.
    return {
      mode: "waiting",
      fraction: null,
      percent: null,
      segments: 1,
      fill: 0,
      steps: [],
      stepNumber: null,
      stepCount: null,
      name: track?.message || t("job.waiting"),
      description: track?.message ? null : t("job.waiting.more"),
      stats: [elapsedStat],
      finishing: false,
    };
  }

  const toStat = (fraction: number | null, last: boolean): void => {
    if (sub) {
      stats.push({ id: "done", label: t("job.stat.done"), value: statFor(sub) });
      if (sub.unit === "bytes" && speed !== null) stats.push({ id: "speed", label: t("job.stat.speed"), value: t("job.stat.perSecond", { size: formatBytes(speed) }) });
      const enough = fraction !== null && sub.done / sub.total >= 0.03 && speed !== null && track.samples.length >= 3;
      const secondsLeft = enough && speed !== null && last ? (sub.total - sub.done) / speed : null;
      const text = timeLeftText(secondsLeft);
      if (text) stats.push({ id: "left", label: t("job.stat.left"), value: text });
    }
    stats.push(elapsedStat);
  };

  if (!stepped) {
    // One piece of work with real counts: a plain percentage.
    const fraction = subFraction as number;
    toStat(fraction, true);
    return {
      mode: "determinate",
      fraction,
      percent: Math.round(fraction * 100),
      segments: 1,
      fill: fraction,
      steps: [],
      stepNumber: null,
      stepCount: null,
      name: track.message || t("job.working"),
      description: null,
      stats,
      finishing: false,
    };
  }

  const count = total as number;
  const index = track.stepIndex as number;
  const finished = index >= count;
  const active = Math.min(index, count - 1);
  const labels = stepLabels(track, count, options.steps);
  const steps: JobStep[] = labels.map((item, i) => ({ label: item.label, state: finished || i < active ? "done" : i === active ? "doing" : "todo" }));
  const within = finished ? 0 : (subFraction ?? 0);
  const overall = finished ? 1 : (active + within) / count;
  const known = finished || subFraction !== null;
  toStat(known ? overall : null, finished || active === count - 1);
  const current = labels[active];
  return {
    mode: known ? "determinate" : "stepped",
    fraction: known ? overall : null,
    percent: known ? Math.round(overall * 100) : null,
    segments: count,
    fill: finished ? count : active + within,
    steps,
    stepNumber: finished ? count : active + 1,
    stepCount: count,
    name: finished ? t("job.finishing") : current.label,
    description: finished ? t("job.finishing.more") : current.sentence,
    stats,
    finishing: finished,
  };
}

// ---- the screen-reader line: at 25, 50, 75 and 100 percent and when the step changes ----------------------------------------------------------

export const MILESTONES = [25, 50, 75, 100] as const;

/** The highest milestone a percentage has reached, or null below the first. */
export function milestoneOf(percent: number | null): number | null {
  if (percent === null) return null;
  let reached: number | null = null;
  for (const m of MILESTONES) if (percent >= m) reached = m;
  return reached;
}

/** The polite live-region sentence: it changes when a milestone is crossed or the step changes (never on every tick), and never goes back. */
export function useJobAnnouncement(percent: number | null, stepNumber: number | null, stepCount: number | null, stepName: string): string {
  const [text, setText] = useState("");
  const last = useRef<{ milestone: number | null; step: number | null }>({ milestone: null, step: null });
  useEffect(() => {
    const milestone = milestoneOf(percent);
    const reached = last.current;
    if (milestone !== null && (reached.milestone === null || milestone > reached.milestone)) {
      last.current = { milestone, step: stepNumber };
      setText(milestone === 100 ? t("job.announce.done") : t("job.announce.percent", { percent: milestone }));
    } else if (stepNumber !== null && stepNumber !== reached.step) {
      last.current = { milestone: reached.milestone, step: stepNumber };
      if (stepCount !== null && stepCount > 1) setText(t("job.announce.step", { number: stepNumber, total: stepCount, name: stepName }));
    }
  }, [percent, stepNumber, stepCount, stepName]);
  return text;
}

// ---- the folded track of a job, and a number that only moves forward ------------------------------------------------------------------------

/** The track of a job as its progress events arrive; `null` again when the job is gone (so a second job never starts from the first one's numbers). */
export function useJobTrack(progress: JobProgress | null): JobTrack | null {
  const [track, setTrack] = useState<JobTrack | null>(() => (progress ? foldJob(null, progress, Date.now()) : null));
  useEffect(() => {
    if (progress === null) setTrack(null);
    else setTrack((current) => foldJob(current, progress, Date.now()));
  }, [progress]);
  return track;
}

/**
 * A fraction that glides to its target and never goes backwards (a smaller target, for example when the next step begins its own count, is held).
 * With `still` (reduced motion, a hidden window, no animation frames) it simply follows the target. `null` stays `null`.
 */
export function useSmoothFraction(target: number | null, still: boolean): number | null {
  const [shown, setShown] = useState<number | null>(target);
  const ref = useRef<number | null>(target);
  useEffect(() => {
    if (target === null) {
      ref.current = null;
      setShown(null);
      return;
    }
    const from = ref.current ?? 0;
    if (from >= target || still || typeof requestAnimationFrame !== "function") {
      // A lower target is held (progress never moves back); with no motion to show the number simply follows.
      if (from < target || ref.current === null) {
        ref.current = target;
        setShown(target);
      }
      return;
    }
    let frame = 0;
    const tick = () => {
      const current = ref.current ?? from;
      const next = target - current < 0.002 ? target : current + (target - current) * 0.12 + 0.0008;
      ref.current = Math.min(target, next);
      setShown(ref.current);
      if (ref.current < target) frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(frame);
  }, [target, still]);
  return shown;
}
