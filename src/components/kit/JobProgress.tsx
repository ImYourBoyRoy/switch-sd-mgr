// ./src/components/kit/JobProgress.tsx
/**
 * Calm progress for long jobs: the shared progress panel (a ring, the steps, the real numbers) fed by the job's progress events, with a safe
 * Stop. Every long operation uses it, so an install, an add, an update, a move, a removal and a repair all look and read the same. What it
 * shows comes only from the engine's events: with a percentage it shows the percentage, with only numbered steps it shows the steps, and
 * with nothing yet it says so and counts the time (`jobModel.ts`).
 */
import type { ReactNode } from "react";
import { t } from "../../i18n";
import type { JobProgress as JobProgressValue } from "../../api/types";
import { useElapsed } from "./loaderModel";
import { jobView, useJobTrack } from "./jobModel";
import { JobPanel } from "./JobPanel";

export function JobProgress({ title, progress, steps, onCancel, reassurance = "progress.keepPlugged", hints }: { title: string; progress: JobProgressValue | null; steps?: string[]; onCancel?: () => void; reassurance?: "progress.keepPlugged" | "progress.canUse"; /** Quiet extra lines under the numbers ("3 of 15 games checked"). */ hints?: ReactNode }) {
  const track = useJobTrack(progress);
  const elapsed = useElapsed(true);
  const view = jobView(track, { steps, elapsed });
  return <JobPanel title={title} view={view} note={t(reassurance)} stop={onCancel ? { kind: "stop", onStop: onCancel } : undefined} hints={hints} />;
}
