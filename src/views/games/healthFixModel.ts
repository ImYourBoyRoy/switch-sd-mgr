// ./src/views/games/healthFixModel.ts
/**
 * What a Card health finding can fix, in one place (pure): which fix a finding offers, whether the card allows it, the words of its button and the sentence said before it,
 * the care tidy-up it asks for, and the sentence about the empty folders no fix covers. The engine decides what is fixable (`fix_kind`); nothing here looks at a finding's text.
 */
import { t } from "../../i18n";
import type { FixKind, HealthFinding, RemoveItem, TidyCounts } from "../../api/types";

/** The fix a finding offers: the engine's `fixKind`; a finding that only carries the older safe-fix id offers the console clean-up it always had. */
export function fixKindOf(finding: Pick<HealthFinding, "fixKind" | "fixId">): FixKind | undefined {
  return finding.fixKind ?? (finding.fixId ? "console_tidy" : undefined);
}

/** The `tidy` values the care plan takes for a fix that runs through it (the console clean-up and the leftover entries have their own flows). */
export function careTidyOf(kind: FixKind | undefined): string[] | null {
  if (kind === "card_tidy") return ["empty_folders"];
  if (kind === "static_patches") return ["static_patches"];
  return null;
}

/**
 * Whether the finding's fix button is shown: the card may be written, the finding has a fix, and (for the leftover entries, which change games) the app may change this
 * card's games. A card the app may only look at shows no button at all.
 */
export function canFixFinding(finding: Pick<HealthFinding, "fixKind" | "fixId">, writable: boolean, canChangeGames: boolean): boolean {
  const kind = fixKindOf(finding);
  if (!kind || !writable) return false;
  return kind === "archived_entries" ? canChangeGames : true;
}

/** The leftover entries a fix removes, as the removal review takes them: each one whole (an archived game has no files, so only the console's entry goes). */
export function entriesToRemove(finding: Pick<HealthFinding, "fixIds">): RemoveItem[] {
  return (finding.fixIds ?? []).map((gameId) => ({ gameId, parts: "everything" as const }));
}

/** The most names the finding lists before "and N more" (the engine's own sample of ids was at most 20). */
const NAMES_SHOWN = 20;

/** "0100…A000": enough to tell games apart when nothing names one. */
const standIn = (id: string) => t("games.archived.name", { id: `${id.slice(0, 4)}…${id.slice(-4).toUpperCase()}` });

/**
 * The lines under "Technical details" of the archived-games finding: the games' NAMES (the card's list has them; a game nothing can name gets the short stand-in, never the raw id),
 * capped with "and N more". Null for any other finding, which keeps the engine's own lines. `names` is empty until the games are read: no lines then, never raw ids for a moment.
 */
export function archivedNames(finding: Pick<HealthFinding, "fixKind" | "fixIds">, names: ReadonlyMap<string, string>): string[] | null {
  if (finding.fixKind !== "archived_entries") return null;
  const ids = finding.fixIds ?? [];
  if (names.size === 0) return [];
  const lines = ids.slice(0, NAMES_SHOWN).map((id) => names.get(id) ?? standIn(id));
  return ids.length > NAMES_SHOWN ? [...lines, t("remove.confirm.more", { count: ids.length - NAMES_SHOWN })] : lines;
}

/** The sentence said before the button of the leftover entries (the review and the confirmation after it say the same, in the engine's counts). */
export function beforeWords(finding: Pick<HealthFinding, "fixKind" | "count" | "fixCount" | "fixIds">): string | null {
  if (finding.fixKind !== "archived_entries") return null;
  const count = finding.fixCount ?? finding.count ?? finding.fixIds?.length ?? 0;
  return t("fix.archived.before", { count });
}

/** How many empty folders no fix on this screen covers (found, less what each clean-up removes): the one number the quiet sentence uses, or 0. */
export function emptyFoldersLeft(tidy: TidyCounts | undefined): number {
  if (!tidy) return 0;
  return Math.max(0, tidy.emptyFoldersFound - tidy.emptyFoldersRemovable - tidy.emptyFoldersRemovableOnCard);
}

/** The quiet sentence under the console clean-up when some empty folders are covered by no fix; null when every one of them has its own button. */
export function leftWords(tidy: TidyCounts | undefined): string | null {
  const rest = emptyFoldersLeft(tidy);
  return rest > 0 ? t("health.tidy.rest", { count: rest }) : null;
}
