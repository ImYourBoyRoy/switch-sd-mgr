// ./src/views/LoaderGallery.tsx
/**
 * The loader gallery (`?mock=1&gallery=1`): every loading scene and every shape of the long-job progress panel played with made-up
 * progress and discoveries, a reduced-motion switch and the skeleton rows, so the loading look can be judged in the real app or a browser without waiting for a card. It reads and changes nothing.
 */
import { useEffect, useMemo, useState } from "react";
import type { ReactNode } from "react";
import { RefreshCw } from "lucide-react";
import { t } from "../i18n";
import type { StringKey } from "../i18n";
import { applyTheme, readThemeChoice, saveThemeChoice } from "../theme";
import type { ThemeChoice } from "../theme";
import { ThemeChoiceControl } from "../components/ui";
import { cardBeats, libraryBeats, updateBeats } from "../api/mockLoading";
import type { Beat } from "../api/mockLoading";
import type { JobProgress } from "../api/types";
import { EMPTY_SNAPSHOT, InlineLoader, LiveLoader, MotionContext, SkeletonRows, mergeProgress } from "../components/kit";
import type { LoaderSnapshot, PictureScene } from "../components/kit";
import { JobDemo, JobDemoDone } from "./LoaderJobDemos";

export const GALLERY_STEP_MS = 140;
const HOLD_STEPS = 10;

/** The event after `index + 1` beats: running counts, the newest discoveries and (when the total is known) done and total. */
export function eventAt(beats: Beat[], index: number, stage: string, determinate: boolean): JobProgress {
  const found: Record<string, number> = {};
  const discovered = beats.slice(0, index + 1).flatMap((beat) => {
    for (const [key, amount] of Object.entries(beat.add ?? {})) found[key] = (found[key] ?? 0) + amount;
    return beat.discovered ?? [];
  });
  const event: JobProgress = { stage, message: beats[index]?.message ?? "", found, discovered };
  if (determinate) {
    event.done = index + 1;
    event.total = beats.length;
  }
  return event;
}

/** Plays a script again and again: each tick folds one more event into the snapshot, then it holds the finished picture a moment and restarts. */
export function useBeatPlayer(beats: Beat[], opts: { stage: string; determinate: boolean; replay: number }): LoaderSnapshot {
  const [tick, setTick] = useState(0);
  useEffect(() => {
    setTick(0);
    const id = window.setInterval(() => setTick((n) => (n + 1) % (beats.length + HOLD_STEPS)), GALLERY_STEP_MS);
    return () => window.clearInterval(id);
  }, [beats, opts.replay]);
  return useMemo(() => {
    const index = Math.min(tick, beats.length - 1);
    let snapshot = EMPTY_SNAPSHOT;
    // Fold the events in order so counts, discoveries and numbered steps accumulate exactly as a real run's would.
    for (let i = 0; i <= index; i += 1) {
      snapshot = mergeProgress(snapshot, eventAt(beats, i, opts.stage, opts.determinate));
    }
    return snapshot;
  }, [beats, tick, opts.stage, opts.determinate]);
}

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="lg-section">
      <h2>{title}</h2>
      {children}
    </section>
  );
}

function Scene({
  scene,
  beats,
  title,
  determinate,
  replay,
  size,
}: {
  scene: PictureScene;
  beats: Beat[];
  title: string;
  determinate: boolean;
  replay: number;
  size?: "md" | "sm";
}) {
  const snapshot = useBeatPlayer(beats, { stage: scene === "card" ? "card:read" : scene, determinate, replay });
  return <LiveLoader scene={scene} snapshot={snapshot} title={title} size={size} note={t("progress.canUse")} />;
}

/** The snapshot after every beat of a script (the picture a finished, failed or stopped run leaves behind). */
function endSnapshot(beats: Beat[], stage: string): LoaderSnapshot {
  let snapshot = EMPTY_SNAPSHOT;
  beats.forEach((_, i) => {
    snapshot = mergeProgress(snapshot, eventAt(beats, i, stage, true));
  });
  return snapshot;
}

const ENDINGS = ["working", "done", "error", "cancelled"] as const;

/** Every scene in each of its endings, side by side: working, finished, went wrong, stopped. Still pictures, with the words that say how it ended. */
function Endings({ scenes }: { scenes: Array<{ scene: PictureScene; beats: Beat[]; title: string; stage: string }> }) {
  return (
    <div className="lg-endings">
      {scenes.map(({ scene, beats, title, stage }) => {
        const snapshot = endSnapshot(beats, stage);
        return ENDINGS.map((state) => (
          <div className="lg-ending" key={`${scene}-${state}`}>
            <h3 className="lg-ending-label">{`${title}: ${t(`loader.gallery.state.${state}` as StringKey)}`}</h3>
            <LiveLoader scene={scene} snapshot={state === "done" ? snapshot : { ...snapshot, done: Math.floor((snapshot.total ?? 2) * (state === "working" ? 0.5 : 0.7)) }} title={title} size="sm" state={state} />
          </div>
        ));
      })}
    </div>
  );
}

export function LoaderGallery() {
  const [still, setStill] = useState(false);
  const [determinate, setDeterminate] = useState(true);
  const [replay, setReplay] = useState(0);
  const [theme, setTheme] = useState<ThemeChoice>(readThemeChoice);
  const card = useMemo(cardBeats, []);
  const library = useMemo(libraryBeats, []);
  const updates = useMemo(updateBeats, []);

  const chooseTheme = (choice: ThemeChoice) => {
    setTheme(choice);
    saveThemeChoice(choice);
    applyTheme(choice);
  };

  return (
    <MotionContext.Provider value={still ? "still" : "auto"}>
      <div className="loader-gallery-scroll">
        <main className="loader-gallery">
          <header className="lg-head">
            <h1>{t("loader.gallery.title")}</h1>
            <p>{t("loader.gallery.intro")}</p>
            <div className="lg-controls">
              <label className="switch-row">
                <input type="checkbox" checked={still} onChange={(e) => setStill(e.target.checked)} /> {t("loader.gallery.reduced")}
              </label>
              <div className="segmented" role="radiogroup" aria-label={t("loader.gallery.mode.label")}>
                <button type="button" role="radio" aria-checked={determinate} onClick={() => setDeterminate(true)}>
                  {t("loader.gallery.mode.determinate")}
                </button>
                <button type="button" role="radio" aria-checked={!determinate} onClick={() => setDeterminate(false)}>
                  {t("loader.gallery.mode.discovery")}
                </button>
              </div>
              <ThemeChoiceControl choice={theme} onChange={chooseTheme} />
              <button type="button" className="btn-secondary" onClick={() => setReplay((n) => n + 1)}>
                <RefreshCw size={16} aria-hidden="true" /> {t("loader.gallery.replay")}
              </button>
            </div>
            <p className="drawer-note">{t("loader.gallery.reducedHint")}</p>
          </header>

          <div className="lg-grid">
            <Section title={t("loader.gallery.scene.card")}>
              <Scene scene="card" beats={card} title={t("loader.title.card")} determinate={determinate} replay={replay} />
            </Section>
            <Section title={t("loader.gallery.scene.library")}>
              <Scene scene="library" beats={library} title={t("loader.title.library")} determinate={determinate} replay={replay} />
            </Section>
            <Section title={t("loader.gallery.scene.updates")}>
              <Scene scene="updates" beats={updates} title={t("loader.title.updates")} determinate={determinate} replay={replay} />
            </Section>
            <Section title={t("loader.gallery.scene.inline")}>
              <div className="lg-inline">
                <button type="button" className="btn-secondary" disabled>
                  <InlineLoader size="sm" hideLabel label={t("loader.gallery.demo.button")} /> {t("loader.gallery.demo.button")}
                </button>
                <InlineLoader label={t("loader.gallery.demo.panel")} />
                <InlineLoader size="sm" label={t("loader.working")} />
              </div>
              <Scene scene="card" beats={card} title={t("loader.title.card")} determinate={determinate} replay={replay} size="sm" />
            </Section>
          </div>

          <Section title={t("loader.gallery.jobs")}>
            <p className="drawer-note">{t("loader.gallery.jobs.intro")}</p>
            <div className="lg-jobs">
              <JobDemo kind="bytes" title={t("loader.gallery.job.bytes")} replay={replay} />
              <JobDemo kind="steps" title={t("loader.gallery.job.steps")} replay={replay} />
              <JobDemo kind="single" title={t("loader.gallery.job.single.title")} replay={replay} />
              <JobDemo kind="waiting" title={t("loader.gallery.job.waiting")} replay={replay} />
              <JobDemoDone title={t("loader.gallery.job.done")} />
            </div>
          </Section>

          <Section title={t("loader.gallery.states")}>
            <Endings
              scenes={[
                { scene: "card", beats: card, title: t("loader.title.card"), stage: "card:read" },
                { scene: "library", beats: library, title: t("loader.title.library"), stage: "library" },
                { scene: "updates", beats: updates, title: t("loader.title.updates"), stage: "updates" },
              ]}
            />
          </Section>

          <Section title={t("loader.gallery.scene.skeleton")}>
            <div className="lg-skeletons">
              <SkeletonRows kind="games" count={4} />
              <SkeletonRows kind="found" count={3} />
              <SkeletonRows kind="sources" count={3} />
            </div>
          </Section>
          <p>
            <a href="?mock=1">{t("loader.gallery.back")}</a>
          </p>
        </main>
      </div>
    </MotionContext.Provider>
  );
}

export default LoaderGallery;
