// @vitest-environment jsdom
// ./src/components/kit/jobProgress.test.tsx
/**
 * The long-job progress panel (jobModel.ts, JobPanel.tsx, JobProgress.tsx): what the ring says is decided only from what the engine sent. Real counts give
 * a percentage, numbered steps alone give "2 of 3 steps" and no percentage, nothing gives an honest waiting state with the time so far; speed and time left
 * come from real samples and are never shown early; the number never goes backwards; the screen reader hears 25, 50, 75 and 100 percent once each.
 */
import { afterEach, describe, expect, it } from "vitest";
import { act, cleanup, render, renderHook, screen, within } from "@testing-library/react";
import { t } from "../../i18n";
import type { JobProgress as JobProgressValue } from "../../api/types";
import { JobProgress } from "./JobProgress";
import { StageStrip, stageStripView } from "./StageStrip";
import { MotionContext } from "./loaderModel";
import { foldJob, jobView, milestoneOf, plannedSentences, speedOf, startTrack, timeLeftText, useJobAnnouncement, useJobTrack, useSmoothFraction } from "./jobModel";
import type { JobTrack } from "./jobModel";

afterEach(cleanup);

const step = (index: number, total: number, message: string): JobProgressValue => ({ stage: `step-${index}`, message, done: index, total });
const fold = (events: JobProgressValue[], at = 0): JobTrack => events.reduce<JobTrack | null>((track, event, i) => foldJob(track, event, at + i * 1000), null) as JobTrack;

describe("foldJob and jobView: three honest modes", () => {
  it("numbered steps alone: stepped, the step count in the ring, and no percentage", () => {
    const track = fold([step(1, 3, t("run.step.build")), step(1, 3, "building the install")]);
    const view = jobView(track, { elapsed: 12 });
    expect(view.mode).toBe("stepped");
    expect(view.percent).toBeNull();
    expect(view.fraction).toBeNull();
    expect(view.stepNumber).toBe(2);
    expect(view.stepCount).toBe(3);
    expect(view.segments).toBe(3);
    expect(view.steps.map((s) => s.state)).toEqual(["done", "doing", "todo"]);
    // Time so far is always honest; there is no speed, no bytes and no time left to show.
    expect(view.stats.map((s) => s.id)).toEqual(["elapsed"]);
  });

  it("real byte counts: a percentage, the bytes done, and the speed and time left only once the samples can be trusted", () => {
    const events = (done: number): JobProgressValue => ({ stage: "backup_copy", message: "Copying", done, total: 1000 * 1024 * 1024, found: { bytes: done, bytes_total: 1000 * 1024 * 1024 } });
    const MB = 1024 * 1024;
    let track = foldJob(null, events(100 * MB), 0);
    let view = jobView(track, { elapsed: 0 });
    expect(view.mode).toBe("determinate");
    expect(view.percent).toBe(10);
    expect(view.stats.map((s) => s.id)).toEqual(["done", "elapsed"]);
    track = foldJob(track, events(200 * MB), 2000);
    view = jobView(track, { elapsed: 2 });
    // Two samples are not enough for a time left, even though a speed can be read.
    expect(view.stats.map((s) => s.id)).not.toContain("left");
    track = foldJob(track, events(300 * MB), 4000);
    view = jobView(track, { elapsed: 4 });
    expect(view.stats.map((s) => s.id)).toEqual(["done", "speed", "left", "elapsed"]);
    expect(view.stats.find((s) => s.id === "speed")?.value).toMatch(/50(\.0)? MB a second|MB a second/);
  });

  it("nothing known: waiting, no percentage, no step list, just the time so far", () => {
    const view = jobView(fold([{ stage: "plan", message: "planning the install" }]), { elapsed: 21 });
    expect(view.mode).toBe("waiting");
    expect(view.percent).toBeNull();
    expect(view.steps).toEqual([]);
    expect(view.name).toBe("planning the install");
    expect(jobView(null, { elapsed: 0 }).name).toBe(t("job.waiting"));
  });

  it("counts inside a numbered step make a real overall percentage, and a new step starts its own count", () => {
    const inside = (done: number): JobProgressValue => ({ stage: "step-1", message: "Writing", done: 1, total: 4, found: { files: done, files_total: 10 } });
    const track = fold([step(1, 4, "Writing"), inside(5)]);
    const view = jobView(track, { elapsed: 3 });
    expect(view.mode).toBe("determinate");
    expect(view.percent).toBe(Math.round(((1 + 0.5) / 4) * 100));
    const next = foldJob(track, step(2, 4, "Checking"), 5000);
    expect(next.sub).toBeNull();
    expect(jobView(next, { elapsed: 5 }).mode).toBe("stepped");
  });

  it("when every step is done but the job has not finished it says it is finishing, never 100 percent early", () => {
    const view = jobView(fold([step(0, 3, "a"), step(3, 3, "")]), { elapsed: 9 });
    expect(view.finishing).toBe(true);
    expect(view.steps.every((s) => s.state === "done")).toBe(true);
    expect(view.name).toBe(t("job.finishing"));
  });

  it("names the steps that have not started yet for the jobs the app knows (install: three steps)", () => {
    const track = fold([step(0, 3, t("run.step.build"))]);
    const planned = plannedSentences(track, 3);
    expect(planned).not.toBeNull();
    expect(planned).toHaveLength(3);
    expect(planned?.[0]).toBe(t("run.step.build"));
    expect(jobView(track, { elapsed: 0 }).steps.every((s) => !/^Step \d of \d$/.test(s.label))).toBe(true);
  });
});

describe("speed, time left and announcements", () => {
  it("reads the speed from recent samples only, and not from fewer than two or too close together", () => {
    expect(speedOf([])).toBeNull();
    expect(speedOf([{ at: 0, done: 0 }])).toBeNull();
    expect(speedOf([{ at: 0, done: 0 }, { at: 1000, done: 500 }])).toBeNull();
    expect(speedOf([{ at: 0, done: 0 }, { at: 2000, done: 1000 }])).toBe(500);
    expect(speedOf([{ at: 0, done: 10 }, { at: 3000, done: 10 }])).toBeNull();
  });

  it("rounds the time left up, never promises under ten seconds, and says nothing while it cannot be trusted", () => {
    expect(timeLeftText(null)).toBeNull();
    expect(timeLeftText(Number.NaN)).toBeNull();
    expect(timeLeftText(-1)).toBeNull();
    expect(timeLeftText(4)).toBe(t("job.left.soon"));
    expect(timeLeftText(21)).toBe(t("job.left.seconds", { count: 25 }));
    expect(timeLeftText(70)).toBe(t("job.left.minute"));
    expect(timeLeftText(600)).toBe(t("job.left.minutes", { count: 10 }));
  });

  it("a milestone is the highest of 25, 50, 75 and 100 that has been reached", () => {
    expect([null, 0, 24, 25, 49, 50, 74, 75, 99, 100].map(milestoneOf)).toEqual([null, null, null, 25, 25, 50, 50, 75, 75, 100]);
  });

  it("the live line speaks at each milestone once, and on a new step, and never repeats or goes back", () => {
    const { result, rerender } = renderHook((p: { percent: number | null; step: number; name: string }) => useJobAnnouncement(p.percent, p.step, 3, p.name), { initialProps: { percent: 0 as number | null, step: 1, name: "Get ready" } });
    expect(result.current).toBe(t("job.announce.step", { number: 1, total: 3, name: "Get ready" }));
    rerender({ percent: 10, step: 1, name: "Get ready" });
    expect(result.current).toBe(t("job.announce.step", { number: 1, total: 3, name: "Get ready" }));
    rerender({ percent: 26, step: 1, name: "Get ready" });
    expect(result.current).toBe(t("job.announce.percent", { percent: 25 }));
    rerender({ percent: 30, step: 1, name: "Get ready" });
    expect(result.current).toBe(t("job.announce.percent", { percent: 25 }));
    rerender({ percent: 80, step: 2, name: "Write" });
    expect(result.current).toBe(t("job.announce.percent", { percent: 75 }));
    rerender({ percent: 100, step: 3, name: "Check" });
    expect(result.current).toBe(t("job.announce.done"));
  });
});

describe("the number only moves forward", () => {
  it("follows the target when there is no motion, holds a lower target and goes back to null when the job is gone", () => {
    const { result, rerender } = renderHook((p: { target: number | null }) => useSmoothFraction(p.target, true), { initialProps: { target: 0.2 as number | null } });
    expect(result.current).toBe(0.2);
    rerender({ target: 0.6 });
    expect(result.current).toBe(0.6);
    rerender({ target: 0.3 });
    expect(result.current).toBe(0.6);
    rerender({ target: null });
    expect(result.current).toBeNull();
  });

  it("useJobTrack starts from nothing for a second job", () => {
    const { result, rerender } = renderHook((p: { progress: JobProgressValue | null }) => useJobTrack(p.progress), { initialProps: { progress: step(1, 3, "a") as JobProgressValue | null } });
    expect(result.current?.stepIndex).toBe(1);
    rerender({ progress: null });
    expect(result.current).toBeNull();
    rerender({ progress: step(0, 2, "b") });
    expect(result.current?.stepTotal).toBe(2);
    expect(startTrack(5).startedAt).toBe(5);
  });
});

describe("the panel", () => {
  const stages = [{ id: "a", label: "Download" }, { id: "b", label: "Check" }, { id: "c", label: "Place" }];
  const still = (node: React.ReactNode) => render(<MotionContext.Provider value="still">{node}</MotionContext.Provider>);

  it("draws a progress bar with its value, the title, the step list with the state of each step, the plugged-in note and an equal Stop", () => {
    let stopped = 0;
    still(<JobProgress title="Installing Castle" progress={{ stage: "backup_copy", message: "Copying", done: 50, total: 100, found: { bytes: 50, bytes_total: 100 } }} onCancel={() => (stopped += 1)} />);
    expect(screen.getByRole("heading", { name: "Installing Castle" })).toBeTruthy();
    const bar = screen.getByRole("progressbar");
    expect(bar.getAttribute("aria-valuenow")).toBe("50");
    expect(bar.getAttribute("aria-valuemin")).toBe("0");
    expect(bar.getAttribute("aria-valuemax")).toBe("100");
    expect(screen.getByText(t("progress.keepPlugged"))).toBeTruthy();
    expect(screen.getByText(t("progress.cancelSafe"))).toBeTruthy();
    const stop = screen.getByRole("button", { name: t("progress.cancel") });
    expect(stop.className).toBe("btn-secondary");
    act(() => stop.click());
    expect(stopped).toBe(1);
  });

  it("with only numbered steps it has no percent sign anywhere and says which step it is on; the current step is marked for assistive technology", () => {
    still(<JobProgress title="Update" progress={step(1, 3, "building the install")} />);
    expect(document.body.textContent).not.toMatch(/\d\s*%/);
    expect(screen.getByRole("progressbar").getAttribute("aria-valuenow")).toBeNull();
    const list = screen.getByRole("list", { name: t("loader.stages.label") });
    const items = within(list).getAllByRole("listitem");
    expect(items).toHaveLength(3);
    expect(items.map((li) => li.getAttribute("data-state"))).toEqual(["done", "current", "todo"]);
    expect(items.filter((li) => li.getAttribute("aria-current") === "step")).toHaveLength(1);
    expect(screen.queryByRole("button", { name: t("progress.cancel") })).toBeNull();
  });

  it("with nothing yet it says it is getting started and counts the time, with no percentage", () => {
    still(<JobProgress title="Move" progress={null} />);
    expect(screen.getByText(t("job.waiting"))).toBeTruthy();
    expect(document.body.textContent).not.toMatch(/\d\s*%/);
    expect(screen.getByRole("progressbar").getAttribute("aria-valuenow")).toBeNull();
  });

  it("the care stage strip is the same panel: its stages are the steps and the bar value is the stage's own percent", () => {
    still(<StageStrip title="Getting the firmware ready" stages={stages} current="b" nowText="Checking" countText="1 of 2" fraction={0.5} message="" timeText={null} stop={{ kind: "none", why: "This step cannot be stopped." }} />);
    expect(screen.getByRole("progressbar").getAttribute("aria-valuenow")).toBe("50");
    expect(screen.getAllByRole("listitem")).toHaveLength(3);
    const view = stageStripView({ stages: [{ id: "a", label: "A" }, { id: "b", label: "B" }], current: "a", nowText: "Now", countText: "1 of 4", fraction: 0.25 });
    expect(view.segments).toBe(2);
    expect(view.steps.map((s) => s.state)).toEqual(["doing", "todo"]);
  });
});
