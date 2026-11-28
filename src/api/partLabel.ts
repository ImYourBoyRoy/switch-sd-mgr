// ./src/api/partLabel.ts
/**
 * The words for one part of a game, from what the engine says about it. An extra shows its name when one is known (from the
 * optional online title list or the library) and otherwise a plain stand-in with its number and the end of its id; it is
 * never called "Extra pack" or "Unnamed". Every sentence goes through t().
 */
import { t } from "../i18n";
import type { GamePart } from "./types";

/** "Extra 3 (…b003)" for an extra nothing could name. */
export function extraStandIn(part: Pick<GamePart, "number" | "shortId" | "titleId">, position?: number): string {
  return t("extras.standin", { number: part.number ?? position ?? 0, id: part.shortId ?? `…${part.titleId.slice(-4).toLowerCase()}` });
}

/** The name of an extra, or its stand-in. */
export function extraName(part: GamePart, position?: number): string {
  return part.name ?? extraStandIn(part, position);
}

/** "Extra 3: Expansion Pass" (a name is known) or "Extra 3 (…b003)": one line that tells one extra from the others. */
export function extraLine(part: GamePart, position?: number): string {
  const number = part.number ?? position;
  return part.name && number != null ? t("extras.line", { number, name: part.name }) : extraName(part, position);
}

/** Where a name came from, in a small hint. */
export function nameSourceHint(source: GamePart["nameSource"]): string | null {
  if (source === "online") return t("extras.source.online");
  if (source === "library") return t("extras.source.library");
  return null;
}
