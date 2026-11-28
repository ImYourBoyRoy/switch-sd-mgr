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
