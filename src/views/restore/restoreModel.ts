// ./src/views/restore/restoreModel.ts
/**
 * The pure side of "Put my emuMMC back from a backup": which sentence the screen opens with, which backup is the obvious one, how a backup is named
 * and described, and how the engine's stages become the four stages a person sees. The engine decides everything that matters (the size check,
 * the checksum, the refusals); this only chooses words.
 */
import { t } from "../../i18n";
import { formatBytes } from "../../api/format";
import type { CardStatus } from "../../api/careTypes";
import type { EmummcBackupImage, EmummcRestore } from "../../api/restoreTypes";
import type { Mood } from "../../components/kit";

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

/** What the screen needs to know about the chosen card's emuMMC, from the care status: its kind and whether the card may be changed. */
export type RestoreCard = "ready" | "none" | "other";

export function restoreCardOf(status: CardStatus): RestoreCard {
  if (status.card.kind !== "switch_card") return "other";
  const kind = status.card.facts?.emummc?.kind ?? null;
  return kind === "partition" || kind === "files" ? "ready" : "none";
}

/** The newest backup that can fit this card (the list is newest first); an image whose size is not known to fit still counts. */
export function pickDefault(images: EmummcBackupImage[]): EmummcBackupImage | null {
  return images.find((image) => image.fits !== false) ?? null;
}

export interface RestoreHero {
  mood: Mood;
  title: string;
  detail: string;
  /** The primary button acts on this backup (null: there is no button). */
  action: EmummcBackupImage | null;
}

export function heroOf(card: RestoreCard, canChange: boolean, images: EmummcBackupImage[], cardName: string, folder: string): RestoreHero {
  if (card === "other") return { mood: "neutral", title: t("restore.hero.other"), detail: t("restore.hero.other.detail"), action: null };
  if (card === "none") return { mood: "neutral", title: t("restore.hero.none", { name: cardName }), detail: t("restore.hero.none.detail"), action: null };
  if (images.length === 0) return { mood: "neutral", title: t("restore.hero.empty"), detail: t("restore.hero.empty.detail", { folder }), action: null };
  const choice = pickDefault(images);
  if (!choice) return { mood: "attention", title: t("restore.hero.nofit", { name: cardName }), detail: t("restore.hero.nofit.detail"), action: null };
  if (!canChange) return { mood: "neutral", title: t("restore.hero.lookOnly"), detail: t("restore.hero.lookOnly.detail"), action: null };
  return { mood: "behind", title: t("restore.hero.ready", { name: cardName }), detail: t("restore.hero.ready.detail", { count: images.length }), action: choice };
}

/** "Backup from 25 Nov 2026", or the file's own name when the system did not say when it was made. */
export function backupTitle(image: EmummcBackupImage): string {
  const time = image.modified ? Date.parse(image.modified) : NaN;
  if (Number.isNaN(time)) return image.file_name;
  return t("restore.row.title", { date: new Date(time).toLocaleDateString("en", { day: "numeric", month: "short", year: "numeric" }) });
}

/** The size, the file's name and whether a checksum file sits beside it, in one quiet line. */
export function backupSub(image: EmummcBackupImage): string {
  return [image.file_name, formatBytes(image.bytes), t(image.checksum === "file" ? "restore.row.checksum.file" : "restore.row.checksum.absent")].join(" · ");
}

export function fitsPill(image: EmummcBackupImage): { tone: "good" | "warn" | "neutral"; text: string } {
  if (image.fits === true) return { tone: "good", text: t("restore.pill.fits") };
  if (image.fits === false) return { tone: "warn", text: t("restore.pill.nofit") };
  return { tone: "neutral", text: t("restore.pill.unknown") };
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
