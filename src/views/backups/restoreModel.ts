// ./src/views/backups/restoreModel.ts
/**
 * The pure side of putting an emuMMC back from a backup: how the engine's stages become the four stages a person sees, whether the person may stop,
 * the review's sentences, and the words of the guard (who the backup came from and what a write needs because of it). The engine decides everything
 * that matters (the guard class, the size check, the checksum, the refusals); this only chooses words from its structured answer.
 */
import { t } from "../../i18n";
import { formatBytes } from "../../api/format";
import type { EmummcRestore, RestoreGuard } from "../../api/backupTypes";

/** The four stages of a restore as the person sees them. */
export type RestoreStage = "compare" | "build" | "write" | "verify";
export const RESTORE_STAGES: RestoreStage[] = ["compare", "build", "write", "verify"];

/**
 * The engine's stage names as the person's four. Comparing is reading the card and the backup side by side (the plan, and again before writing);
 * the writer's own steps (`write`, and its check that the card still matches) are "Writing"; only the final read-back is "Checking".
 */
export function restoreStageOf(stage: string): RestoreStage | null {
  if (stage === "plan" || stage === "read" || stage === "compare") return "compare";
  if (stage === "build") return "build";
  if (stage === "restore_write" || stage === "write" || stage === "verify") return "write";
  if (stage === "restore_verify") return "verify";
  return null;
}

/** Whether the person may stop here: the engine looks for a stop while it compares and while it prepares, never once the writer has started. */
export function restoreCanStop(stage: string): boolean {
  const named = restoreStageOf(stage);
  return named === null || named === "compare" || named === "build";
}

/** The review's sentence from the engine's numbers: how many places differ and how much would be written. */
export function reviewSentence(plan: EmummcRestore, cardName: string): string {
  if (plan.outcome === "nothing_to_do") return t("restore.review.nothing", { name: cardName });
  return t("restore.review.sentence", { name: cardName, count: plan.ranges_to_write, size: formatBytes(plan.bytes_to_write) });
}

/** The versions line, when the keys let the engine read them; empty otherwise (never required). */
export function versionsLine(plan: EmummcRestore): string | null {
  if (plan.card_version && plan.image_version) return plan.card_version === plan.image_version ? t("restore.review.versions.same", { version: plan.card_version }) : t("restore.review.versions", { card: plan.card_version, image: plan.image_version });
  return null;
}

/** "console B855-E5CA-1234-ABCD", or that the console is not known. */
function consoleWords(code: string | null | undefined): string {
  return code ? t("restore.guard.console", { code }) : t("restore.guard.console.unknown");
}

/** The one plain sentence that names both sides, built from the guard's own fields (never the engine's English). */
export function guardSentence(guard: RestoreGuard, cardName: string): string {
  const to = t("restore.guard.to", { card: cardName, console: consoleWords(guard.target.console) });
  if (!guard.backup) return t("restore.guard.noRecord", { to });
  const card = guard.backup.card_label ? t("restore.guard.card", { card: guard.backup.card_label }) : t("restore.guard.card.unknown");
  if (guard.identity === "match") return t("restore.guard.match", { card: cardName, console: guard.backup.console ?? "" });
  return t("restore.guard.from", { console: consoleWords(guard.backup.console), card, to });
}

/** Why the guard says what it says (the record, the console codes, or the card). */
export function guardReason(guard: RestoreGuard): string {
  if (guard.identity === "match") return t("restore.guard.reason.match");
  if (guard.identity === "different_card") return t("restore.guard.reason.card");
  if (guard.identity === "different_console") return t("restore.guard.reason.console");
  if (guard.record !== "present") return t("restore.guard.reason.noRecord");
  if (!guard.backup?.console) return t("restore.guard.reason.noCode.backup");
  return t("restore.guard.reason.noCode.card");
}

/** The heading of the guard's box: a match is quiet, anything else says to look first. */
export function guardTitle(guard: RestoreGuard): string {
  return t(guard.identity === "match" ? "restore.guard.title.match" : "restore.guard.title");
}
