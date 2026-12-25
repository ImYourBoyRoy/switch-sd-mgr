// ./src/components/kit/ProgressRing.tsx
/**
 * The ring of the progress panel and the check burst of a finished job. Both are drawn in SVG and CSS from tokens; the words and numbers are
 * outside them (the picture is decoration inside one progress bar), so nothing is said by the picture alone.
 *
 * A ring is `segments` arcs (one per step, or a single full ring) filled by `fill` (in segments: 2.5 means two full and half of the third).
 * Without a known fill the single ring shows a calm turning arc and a stepped ring pulses its current segment, so waiting looks alive without
 * claiming a percentage. A finished ring turns green, draws its check on, pulses a soft ring twice and scatters a few particles (motion-progress.css); the same
 * burst opens the done screen of every job (`DoneBurst`).
 */
import { useId } from "react";
import type { ReactNode } from "react";
import { Check } from "lucide-react";
import type { LucideIcon } from "lucide-react";

const SIZE = 140;
const CENTRE = SIZE / 2;
const RADIUS = 58;
const STROKE = 10;
const GAP = 6; // degrees between segments
// The burst: twelve particles, each with its own reach (how far it flies) and size, so it reads as a scatter and not as a wheel.
const RAYS = 12;
const REACH = [1, 0.74, 1.1, 0.88, 1.04, 0.7, 1.12, 0.82, 0.98, 0.9, 1.08, 0.78];
const SIZES = [0.5, 0.34, 0.42, 0.3, 0.46, 0.36, 0.5, 0.32, 0.4, 0.34, 0.44, 0.3];

export interface ProgressRingProps {
  segments: number;
  /** How much of the ring is full, in segments (0 to `segments`). */
  fill: number;
  /** `waiting` shows a turning arc, `stepped` pulses the current segment, `determinate` just fills. */
  mode: "determinate" | "stepped" | "waiting";
  state?: "working" | "done";
  /** The number or words inside the ring. */
  children?: ReactNode;
  className?: string;
  /** The ring is the panel's one progress bar: it is named by the title and carries the real number (none while the amount is not known). */
  labelledBy?: string;
  valueNow?: number | null;
  valueText?: string;
}

function arc(index: number, segments: number): { start: number; length: number } {
  const span = 360 / segments;
  const gap = segments > 1 ? GAP : 0;
  return { start: -90 + index * span + gap / 2, length: span - gap };
}

function Rays() {
  return (
    <span className="jp-rays" aria-hidden="true">
      {Array.from({ length: RAYS }, (_, i) => (
        <i key={i} style={{ ["--a" as string]: `${(360 / RAYS) * i + (i % 2 === 0 ? 0 : 7)}deg`, ["--k" as string]: REACH[i], ["--sz" as string]: `${SIZES[i]}rem` }} />
      ))}
    </span>
  );
}

export function ProgressRing({ segments, fill, mode, state = "working", children, className, labelledBy, valueNow, valueText }: ProgressRingProps) {
  const gradient = `jp-grad-${useId().replace(/:/g, "")}`;
  const done = state === "done";
  // A finished ring closes into one unbroken circle.
  const count = done ? 1 : Math.max(1, Math.round(segments));
  const full = done ? 1 : Math.min(count, Math.max(0, fill));
  const current = Math.min(count - 1, Math.floor(full >= count ? count - 1 : full));
  const here = arc(current, count);
  const head = here.start + here.length * (full >= count ? 1 : full - Math.floor(full));
  const cap = count === 1 ? "round" : "butt";
  return (
    <div className={className ? `jp-ring ${className}` : "jp-ring"} data-mode={mode} data-state={state} role="progressbar" aria-labelledby={labelledBy} aria-valuemin={0} aria-valuemax={100} aria-valuenow={valueNow ?? undefined} aria-valuetext={valueText}>
      <span className="jp-glow" />
      <svg viewBox={`0 0 ${SIZE} ${SIZE}`} focusable="false">
        <defs>
          <linearGradient id={gradient} gradientUnits="userSpaceOnUse" x1="14" y1="14" x2="126" y2="126">
            <stop offset="0" className="jp-stop-a" />
            <stop offset="1" className="jp-stop-b" />
          </linearGradient>
        </defs>
        {Array.from({ length: count }, (_, i) => {
          const { start, length } = arc(i, count);
          const share = Math.min(1, Math.max(0, full - i));
          const isNow = !done && i === current;
          return (
            <g key={i} transform={`rotate(${start} ${CENTRE} ${CENTRE})`}>
              <circle className="jp-track" cx={CENTRE} cy={CENTRE} r={RADIUS} strokeWidth={STROKE} pathLength={360} strokeDasharray={`${length} ${360 - length}`} strokeLinecap={cap} />
              {mode === "stepped" && isNow && share < 1 ? <circle className="jp-now" cx={CENTRE} cy={CENTRE} r={RADIUS} strokeWidth={STROKE} pathLength={360} strokeDasharray={`${length} ${360 - length}`} strokeLinecap={cap} /> : null}
              {share > 0.004 ? <circle className="jp-fill" cx={CENTRE} cy={CENTRE} r={RADIUS} strokeWidth={STROKE} pathLength={360} strokeDasharray={`${Math.max(0.5, length * share)} ${360 - Math.max(0.5, length * share)}`} strokeLinecap={cap} stroke={done ? undefined : `url(#${gradient})`} /> : null}
            </g>
          );
        })}
        {mode === "waiting" && !done ? (
          <g className="jp-turn">
            <circle className="jp-fill" cx={CENTRE} cy={CENTRE} r={RADIUS} strokeWidth={STROKE} pathLength={360} strokeDasharray="95 265" strokeLinecap="round" stroke={`url(#${gradient})`} transform={`rotate(-90 ${CENTRE} ${CENTRE})`} />
          </g>
        ) : null}
        {mode !== "waiting" && !done && full > 0.004 && full < count ? (
          <g transform={`rotate(${head} ${CENTRE} ${CENTRE})`} className="jp-head">
            <circle cx={CENTRE + RADIUS} cy={CENTRE} r={STROKE * 0.95} className="jp-head-halo" />
            <circle cx={CENTRE + RADIUS} cy={CENTRE} r={STROKE * 0.38} className="jp-head-dot" />
          </g>
        ) : null}
      </svg>
      <span className="jp-sheen" />
      <div className="jp-centre">{done ? <Check className="jp-check" size={44} strokeWidth={2.75} /> : children}</div>
      {done ? <Rays /> : null}
    </div>
  );
}

/** The check that opens the done screen of a job: the finished ring's burst, small, so the person sees the work end before they read the result. */
export function DoneBurst({ label }: { label?: string }) {
  return (
    <span className="jp-done" role={label ? "img" : undefined} aria-label={label} aria-hidden={label ? undefined : "true"}>
      <span className="jp-done-disc">
        <Check size={30} strokeWidth={3} aria-hidden="true" />
      </span>
      <Rays />
    </span>
  );
}

/**
 * The same burst as a glyph, for a place that takes an icon (the mood icon of a summary panel): a check that pops, with the rays around it.
 * It has the shape of a lucide icon so it can be passed wherever one is.
 */
export const DoneMark = (({ size = 24, strokeWidth = 2.5 }: { size?: number | string; strokeWidth?: number | string }) => (
  <span className="jp-donemark">
    <Check size={size} strokeWidth={strokeWidth} aria-hidden="true" />
    <Rays />
  </span>
)) as unknown as LucideIcon;
