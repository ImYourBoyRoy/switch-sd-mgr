// ./src/views/games/healthSplit.ts
/** How a health report's findings split into the three numbers every screen shows (kept apart from the Card health screen so My SD can use it without loading that screen). */
import type { HealthFinding, Severity } from "../../api/types";

const LOOK_RANK: Record<Severity, number> = { problem: 0, warning: 1, advice: 2, info: 3, ok: 4 };

/** How the findings split into the three numbers: fine, worth a look (warnings first, then ideas and notes), and wrong. */
export function splitFindings(findings: readonly HealthFinding[]): { good: HealthFinding[]; look: HealthFinding[]; problems: HealthFinding[] } {
  return {
    good: findings.filter((f) => f.severity === "ok"),
    look: findings.filter((f) => f.severity === "info" || f.severity === "advice" || f.severity === "warning").sort((a, b) => LOOK_RANK[a.severity] - LOOK_RANK[b.severity]),
    problems: findings.filter((f) => f.severity === "problem"),
  };
}
