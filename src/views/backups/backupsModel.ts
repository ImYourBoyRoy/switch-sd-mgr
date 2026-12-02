// ./src/views/backups/backupsModel.ts
/**
 * The pure side of the Backups screen: which sentence it opens with, how a backup is named and described, which pills it wears (checked or not, which
 * card and console it came from, whether it fits this card), and how the engine's stages become the two stages of a backup. The engine decides
 * everything that matters (what is a backup of THIS emuMMC, the guards, the free space rule); this only chooses words.
 */
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { formatBytes } from "../../api/format";
import type { CardStatus } from "../../api/careTypes";
import type { BackupGuardClass, BackupsForCard, EmummcBackupImage } from "../../api/backupTypes";
import type { Mood } from "../../components/kit";
import type { PillTone } from "../../components/kit/StatusPill";

/** The two stages of a backup as the person sees them: copying the emuMMC, then reading the copy back. */
export type BackupStage = "copy" | "check";
export const BACKUP_STAGES: BackupStage[] = ["copy", "check"];

export function backupStageOf(stage: string): BackupStage | null {
  if (stage === "plan" || stage === "backup_copy") return "copy";
  if (stage === "backup_verify") return "check";
  return null;
}

/** What the screen knows about the chosen card's emuMMC, from the care status: ready (it has one), none, or not a Switch card. */
export type BackupCard = "ready" | "none" | "other";

export function backupCardOf(status: CardStatus): BackupCard {
  if (status.card.kind !== "switch_card") return "other";
  const kind = status.card.facts?.emummc?.kind ?? null;
  return kind === "partition" || kind === "files" ? "ready" : "none";
}

/** "25 Nov 2026" from the engine's RFC 3339 time (the person's own time zone); empty when it cannot be read. */
export function dateText(iso: string | null | undefined): string {
  const time = iso ? Date.parse(iso) : NaN;
  if (Number.isNaN(time)) return "";
  return new Date(time).toLocaleDateString("en", { day: "numeric", month: "short", year: "numeric" });
}

export interface BackupHero {
  mood: Mood;
  title: string;
  detail: string;
  /** The primary button makes a backup. */
  canMake: boolean;
}

/** The top of the screen: whether this emuMMC has a backup, whether it was checked, and the one button. */
export function heroOf(card: BackupCard, forCard: BackupsForCard | null, cardName: string): BackupHero {
  if (card === "other") return { mood: "neutral", title: t("backups.status.other"), detail: t("backups.status.other.detail"), canMake: false };
  if (card === "none") return { mood: "neutral", title: t("backups.status.noEmummc", { name: cardName }), detail: t("backups.status.noEmummc.detail"), canMake: false };
  if (!forCard || forCard.state === "none") return { mood: "behind", title: t("backups.status.none", { name: cardName }), detail: t("backups.status.none.detail"), canMake: true };
  const date = dateText(forCard.newest_created);
  if (forCard.state === "unchecked") return { mood: "attention", title: t("backups.status.unchecked", { date }), detail: t("backups.status.unchecked.detail"), canMake: true };
  return { mood: "current", title: t("backups.status.verified", { date }), detail: t("backups.status.verified.detail"), canMake: true };
}

/** "Backup from 1 Dec 2026", or the file's own name when no date is known. */
export function backupTitle(image: EmummcBackupImage): string {
  const date = dateText(image.manifest?.created ?? image.modified);
  return date ? t("backups.row.title", { date }) : image.file_name;
}

/** Where it came from, what it is and what is known about it, in one quiet line. */
export function backupSub(image: EmummcBackupImage): string {
  const m = image.manifest;
  const parts: string[] = [];
  if (m?.source.label && m.console.fingerprint) parts.push(t("backups.row.from", { card: m.source.label, console: m.console.fingerprint }));
  else if (m?.source.label) parts.push(t("backups.row.from.card", { card: m.source.label }));
  else if (m?.console.fingerprint) parts.push(t("backups.row.from.console", { console: m.console.fingerprint }));
  else parts.push(t("backups.row.from.unknown"));
  if (m?.emummc.kind) parts.push(t(m.emummc.kind === "files" ? "backups.row.kind.files" : "backups.row.kind.partition"));
  parts.push(formatBytes(image.bytes));
  if (m?.firmware_version) parts.push(t("backups.row.firmware", { version: m.firmware_version }));
  if (m?.reason && m.reason !== "manual") parts.push(t(m.reason === "before restore" ? "backups.row.reason.restore" : "backups.row.reason.firmware"));
  return parts.join(" · ");
}

/** The line about checking: when the copy was last read back and matched, or that it was not. */
export function checkedLine(image: EmummcBackupImage): string {
  if (image.verified === "verified") return t("backups.row.checked", { date: dateText(image.manifest?.verified_at) });
  if (image.verified === "damaged") return t("backups.row.damaged");
  if (image.verified === "changed") return t("backups.row.changed");
  if (image.record === "present") return t("backups.row.checked.never");
  return image.checksum === "file" ? t("backups.row.checksum.file") : t("backups.row.checksum.absent");
}

export interface Pill {
  tone: PillTone;
  text: string;
}

/** Whether the copy is whole: checked, never checked, damaged, changed, or no record at all. */
export function stateOf(image: EmummcBackupImage): Pill {
  if (image.verified === "damaged") return { tone: "danger", text: t("backups.pill.damaged") };
  if (image.verified === "changed") return { tone: "danger", text: t("backups.pill.changed") };
  if (image.record === "damaged") return { tone: "warn", text: t("backups.pill.badRecord") };
  if (image.record === "absent") return { tone: "neutral", text: t("backups.pill.noRecord") };
  if (image.verified === "verified") return { tone: "good", text: t("backups.pill.verified") };
  return { tone: "neutral", text: t("backups.pill.notChecked") };
}

const ORIGIN: Record<BackupGuardClass, { tone: PillTone; key: StringKey }> = {
  match: { tone: "good", key: "backups.pill.thisCard" },
  different_card: { tone: "warn", key: "backups.pill.otherCard" },
  different_console: { tone: "warn", key: "backups.pill.otherConsole" },
  unknown: { tone: "neutral", key: "backups.pill.unknown" },
};

/** Whether it is a backup of this very emuMMC, another card's, another console's, or one the app cannot place; and whether it fits this card at all. */
export function originOf(image: EmummcBackupImage): Pill | null {
  if (image.layout === "missing") return { tone: "warn", text: t("backups.pill.noEmummc") };
  if (image.layout === "size_differs") return { tone: "warn", text: t("backups.pill.size") };
  if (image.layout === "type_differs") return { tone: "warn", text: t("backups.pill.kind") };
  if (!image.guard) return null;
  const entry = ORIGIN[image.guard];
  return { tone: entry.tone, text: t(entry.key) };
}
