// ./src/components/kit/LoadingStrip.tsx
/**
 * The calm way to say "I am working": one slim strip above the rows that are coming. It carries the stage in words, "n of m" when the engine
 * knows them, the counts the engine has really found (a count appears with its first real number, never as a zero), a quiet sense of time on
 * a long wait, and a finished state ("Done: 6 games") that goes away on its own. Inside the application frame it is drawn in the status bar (a portal),
 * so it never pushes the page down or up; on its own it is one line above the rows. It has no picture to explain, and it speaks through one polite live region. Scenes (the card, a library, a staged job) are kept for the places
 * where their picture carries real information; everything else uses this plus placeholder rows.
 */
import { useEffect, useId } from "react";
import { createPortal } from "react-dom";
import type { ReactNode } from "react";
import { Check } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { useShellSlots } from "../shell/ShellSlots";
import { InlineLoader } from "./Skeletons";
import { announcement, counterText, fractionOf, percentOf, realCounts, useElapsed, useLoaderAttrs, useThrottledText } from "./loaderModel";
import type { LoaderSnapshot } from "./loaderModel";

export interface LoadingStripProps {
  snapshot: LoaderSnapshot;
  /** What is being done, in a few words ("Reading your games"). */
  title: string;
  /** The work is over: the strip shows this sentence with a check mark, then asks to be removed after `lingerMs`. */
  finished?: string | null;
  /** Called once the finished strip has been shown long enough (the screen then removes it). */
  onGone?: () => void;
  lingerMs?: number;
  /** A quiet extra line after a while ("The first time can take about a minute."). */
  slowNote?: string;
  /** Buttons (Stop); the strip never traps focus. */
  actions?: ReactNode;
  className?: string;
}

export function LoadingStrip({ snapshot, title, finished = null, onGone, lingerMs = 2600, slowNote, actions, className }: LoadingStripProps) {
  const titleId = useId();
  const attrs = useLoaderAttrs();
  const working = finished === null;
  const seconds = useElapsed(working);
  const fraction = fractionOf(snapshot);
  const percent = percentOf(snapshot);
  const counter = counterText(snapshot);
  const chips = realCounts(snapshot.found);
  const message = snapshot.message || t("common.loading");
  const spoken = useThrottledText(finished ?? announcement(snapshot), 3000);
  useEffect(() => {
    if (finished === null || !onGone) return;
    const timer = window.setTimeout(onGone, lingerMs);
    return () => window.clearTimeout(timer);
  }, [finished, onGone, lingerMs]);
  const { activity } = useShellSlots();
  const strip = (
    <section className={className ? `loading-strip ${className}` : "loading-strip"} data-state={working ? "working" : "done"} data-docked={activity ? "true" : undefined} aria-busy={working} aria-labelledby={titleId} {...attrs}>
      <div className="ls-row">
        <span className="ls-mark" aria-hidden="true">
          {working ? <InlineLoader hideLabel size="sm" /> : <Check size={16} strokeWidth={2.5} />}
        </span>
        <p className="ls-title" id={titleId}>
          {working ? title : finished}
        </p>
        {working ? <span className="ls-message">{message}</span> : null}
        {working && counter ? <span className="ls-count num">{counter}</span> : null}
        {working && chips.length > 0 ? (
          <ul className="ls-chips" aria-label={t("loader.foundSoFar")}>
            {chips.map(({ key, count }) => (
              <li key={key} className="ls-chip num">
                {t(`loader.count.${key}` as StringKey, { count })}
              </li>
            ))}
          </ul>
        ) : null}
        {working && seconds >= 8 ? <span className="ls-time">{slowNote && seconds >= 12 ? slowNote : t("loader.stillWorking")}</span> : null}
        {actions ? <span className="ls-actions">{actions}</span> : null}
      </div>
      {working ? (
        <div className="ls-meter" role="progressbar" aria-labelledby={titleId} aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent ?? undefined} aria-valuetext={percent !== null ? t("a11y.progress", { percent }) : message} data-determinate={fraction !== null ? "true" : "false"}>
          <span className="ls-meter-fill" style={fraction !== null ? { transform: `scaleX(${fraction})` } : undefined} />
        </div>
      ) : null}
      <p className="sr-only" role="status" aria-live="polite">
        {spoken}
      </p>
    </section>
  );
  // Inside the application frame the strip lives in the status bar, so it appears and goes away without moving anything on the page.
  return activity ? createPortal(strip, activity) : strip;
}
