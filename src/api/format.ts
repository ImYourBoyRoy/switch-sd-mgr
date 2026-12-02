// ./src/api/format.ts
/** Small formatting helpers shared by screens; no jargon, no hidden rounding surprises. */
import { t } from "../i18n";

const UNITS = ["B", "KB", "MB", "GB", "TB"] as const;

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  let value = bytes;
  let unit = 0;
  while (value >= 1000 && unit < UNITS.length - 1) {
    value /= 1000;
    unit += 1;
  }
  const digits = unit === 0 ? 0 : value >= 100 ? 0 : value >= 10 ? 1 : 2;
  return `${value.toFixed(digits)} ${UNITS[unit]}`;
}

export function percent(part: number, whole: number): number {
  if (whole <= 0) return 0;
  return Math.max(0, Math.min(100, Math.round((part / whole) * 100)));
}

export function relativeTime(epochSeconds: number, now = Date.now() / 1000): string {
  const diff = Math.max(0, now - epochSeconds);
  const day = 86400;
  if (diff < 3600) return t("time.justNow");
  if (diff < day) return t("time.hours", { count: Math.floor(diff / 3600) });
  if (diff < day * 2) return t("time.yesterday");
  if (diff < day * 30) return t("time.days", { count: Math.floor(diff / day) });
  if (diff < day * 365) return t("time.months", { count: Math.floor(diff / (day * 30)) });
  return t("time.years", { count: Math.floor(diff / (day * 365)) });
}

/** "0:42", "3:12", "1:05:09": how long something has run, as a clock. */
export function clock(seconds: number): string {
  const total = Math.max(0, Math.floor(seconds));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}` : `${m}:${String(s).padStart(2, "0")}`;
}

/**
 * About how long is left, from how long it has run and how far it is (0 to 1): null until the number can be trusted (a few percent done and
 * some seconds in), "less than a minute" near the end, otherwise whole minutes, rounded up so it never promises too much. It is a guess from
 * the speed so far, and the screen says "about".
 */
export function minutesLeft(elapsedSeconds: number, fraction: number | null): number | null {
  if (fraction === null || fraction < 0.03 || fraction >= 1 || elapsedSeconds < 20) return null;
  const left = (elapsedSeconds * (1 - fraction)) / fraction;
  return left < 60 ? 0 : Math.ceil(left / 60);
}
