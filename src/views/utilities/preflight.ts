// ./src/views/utilities/preflight.ts
/**
 * Presentation helpers for the read-only SD preflight report.
 * They hold the wording rules so the panel stays declarative and the rules stay testable.
 */

import type { PreflightReport, PreflightSeverity } from "./types";

export const severityLabels: Record<PreflightSeverity, string> = {
  fail: "Problem",
  warn: "Needs attention",
  info: "Note",
  pass: "OK",
};

export function preflightHeadline(report: PreflightReport): { tone: "success" | "warn" | "error"; text: string } {
  const { fail, warn } = report.summary;
  if (report.state === "unreadable") {
    return { tone: "error", text: "The SD target could not be read." };
  }
  if (fail > 0) {
    return { tone: "error", text: `${fail} problem${fail === 1 ? "" : "s"} to fix before you rely on this card.` };
  }
  if (report.state === "virgin") {
    return { tone: "success", text: "Blank card, ready to be set up." };
  }
  if (report.state === "non_switch_content") {
    return { tone: "warn", text: "This card holds other files and no Switch setup yet." };
  }
  if (warn > 0) {
    return { tone: "warn", text: `${warn} item${warn === 1 ? "" : "s"} need attention.` };
  }
  return { tone: "success", text: "Card looks healthy." };
}

export function formatBytes(bytes: number | null): string {
  if (bytes === null) return "unknown";
  const gib = bytes / 1024 ** 3;
  return gib >= 1 ? `${gib.toFixed(1)} GiB` : `${Math.round(bytes / 1024 ** 2)} MiB`;
}
