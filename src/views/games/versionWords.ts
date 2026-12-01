// ./src/views/games/versionWords.ts
/**
 * One vocabulary for versions, used by every game list and both detail drawers (My Games and the Game library). A game has an "Original release"
 * (version 0), a label the game shows ("1.4.7"), or a plain "Version n"; an update has its label, else "Release n" (its number, `version >> 16`).
 * The drawers used to say "Base", "Release 6", "Update 6" and "1.4.7" for the same thing; they now ask this file. Pure: no engine call.
 */
import { t } from "../../i18n";
import type { GamePart, LibraryPart, LibraryVersion } from "../../api/types";

export type VersionKind = "base" | "update";

/** What an update's version number says: a whole release number (`version` is `release << 16`), else a plain version. */
const isRelease = (version: number) => version > 0 && version % 65536 === 0;

/** A game's own version: its label, else "Original release" or "Version n". */
export function baseWords(v: Pick<LibraryVersion, "version" | "display"> | undefined): string {
  if (!v) return t("library.none");
  if (v.display) return v.display;
  return v.version === 0 ? t("library.version.original") : t("library.version.version", { n: v.version });
}

/** An update's version: its label, else its release number, else a plain version. */
export function updateWords(v: LibraryVersion | undefined): string {
  if (!v) return t("library.none");
  if (v.display) return v.display;
  return v.release !== undefined ? t("library.version.release", { n: v.release }) : t("library.version.version", { n: v.version });
}

/** A version number read from a card (no label to hand): an update's release, a game's original release or a plain version. */
export function numberWords(kind: VersionKind, version: number | undefined): string {
  if (version === undefined) return t("library.none");
  if (kind === "update") return isRelease(version) ? t("library.version.release", { n: version >> 16 }) : t("library.version.version", { n: version });
  return version === 0 ? t("library.version.original") : t("library.version.version", { n: version });
}

/** The version of one part in a drawer (the game or its update), the same words in both drawers. */
export function partWords(part: Pick<GamePart | LibraryPart, "kind" | "version" | "release">): string {
  const kind: VersionKind = part.kind === "update" ? "update" : "base";
  if (kind === "update" && part.release !== undefined && isRelease(part.version)) return t("library.version.release", { n: part.release });
  return numberWords(kind, part.version);
}

/** The title of an update's row: "Update 1.4.7" (its label) or "Update, release 6". */
export function updateTitle(part: Pick<GamePart | LibraryPart, "version" | "release"> & { displayVersion?: string }): string {
  if (part.displayVersion) return t("drawer.update", { version: part.displayVersion });
  const release = part.release ?? (isRelease(part.version) ? part.version >> 16 : undefined);
  return release !== undefined ? t("drawer.update.release", { n: release }) : t("drawer.update.plain");
}
