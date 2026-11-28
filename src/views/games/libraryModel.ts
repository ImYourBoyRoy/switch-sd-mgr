// ./src/views/games/libraryModel.ts
/**
 * The pure parts of the game library list: turning the engine's ordered rows into a flat list of headers and rows, the windowing math that
 * draws only what is on screen (2,000 games stay inside a few dozen elements), the words for a version, and the selection helpers the Add
 * games step uses. No names, versions, counts or tags are worked out here: they are the engine's (core/gamelibrary.rs).
 */
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import type { LibraryFilterId, LibraryGame, LibraryGroup, LibraryPart, LibraryTag, LibraryVersion } from "../../api/types";

/** Heights in rem so the list still fits when the person makes the text larger. */
export const LIBRARY_ROW_REM = 4.25;
export const LIBRARY_HEADER_REM = 2.25;

export type ListEntry = { kind: "header"; key: string; count: number } | { kind: "row"; game: LibraryGame };

/** Rows come ordered by group from the engine; a header goes in wherever the group changes (none for "No groups"). */
export function buildEntries(rows: readonly LibraryGame[], group: LibraryGroup, groups: ReadonlyArray<{ key: string; count: number; start: number }>): ListEntry[] {
  if (group === "none" || groups.length === 0) return rows.map((game) => ({ kind: "row", game }));
  const counts = new Map(groups.map((g) => [g.key, g.count]));
  const entries: ListEntry[] = [];
  let current: string | null = null;
  for (const game of rows) {
    if (game.group !== current) {
      current = game.group;
      entries.push({ kind: "header", key: game.group, count: counts.get(game.group) ?? 0 });
    }
    entries.push({ kind: "row", game });
  }
  return entries;
}

export interface Layout {
  /** Top of every entry in pixels, plus the end: `offsets[entries.length]` is the full height. */
  offsets: number[];
  total: number;
}

export function layoutOf(entries: readonly ListEntry[], rowPx: number, headerPx: number): Layout {
  const offsets = new Array<number>(entries.length + 1);
  let at = 0;
  for (let i = 0; i < entries.length; i += 1) {
    offsets[i] = at;
    at += entries[i].kind === "header" ? headerPx : rowPx;
  }
  offsets[entries.length] = at;
  return { offsets, total: at };
}

/** The entries that overlap the viewport (plus `overscan` pixels each side), found by binary search. `end` is exclusive. */
export function visibleRange(layout: Layout, scrollTop: number, viewport: number, overscan = 240): { start: number; end: number } {
  const count = layout.offsets.length - 1;
  if (count <= 0) return { start: 0, end: 0 };
  const from = Math.max(0, scrollTop - overscan);
  const to = scrollTop + viewport + overscan;
  let lo = 0;
  let hi = count;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (layout.offsets[mid + 1] <= from) lo = mid + 1;
    else hi = mid;
  }
  const start = lo;
  let end = start;
  while (end < count && layout.offsets[end] < to) end += 1;
  return { start, end };
}

/** The group header that is in force at the top of the viewport (the last header at or above it), for the sticky bar. */
export function stickyHeader(entries: readonly ListEntry[], layout: Layout, scrollTop: number): { key: string; count: number } | null {
  let lo = 0;
  let hi = entries.length - 1;
  let at = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (layout.offsets[mid] <= scrollTop) {
      at = mid;
      lo = mid + 1;
    } else hi = mid - 1;
  }
  for (let i = Math.max(0, at); i >= 0; i -= 1) {
    const entry = entries[i];
    if (entry?.kind === "header") return { key: entry.key, count: entry.count };
  }
  return null;
}

/** The words above a group of rows: the letter, the folder's name, or the status in words. */
export function groupTitle(group: LibraryGroup, key: string): string {
  if (group === "status") return t(`library.group.status.${key}` as StringKey);
  if (group === "letter" && key === "#") return t("library.group.other");
  return key;
}

/** What the filter menu and chips offer, in this order. The card ones appear only when a card is being compared. */
export const LIBRARY_FILTERS: LibraryFilterId[] = ["complete", "missing_update", "missing_extras", "damaged", "duplicate", "no_base", "on_card", "not_on_card"];
export const CARD_FILTERS: LibraryFilterId[] = ["on_card", "not_on_card"];
/** The chips of the Add games step: what the person can still add, and what cannot be added. */
export const ADD_FILTERS: LibraryFilterId[] = ["ready", "new_to_card", "update_ready", "extras_ready", "cant_add"];

/** A base version in words: the label the game shows, else "Original" or "Version n". */
export function baseText(v: LibraryVersion | undefined): string {
  if (!v) return t("library.none");
  if (v.display) return v.display;
  return v.version === 0 ? t("library.version.original") : t("library.version.version", { n: v.version });
}

/** An update in words: the label the game shows, else its release number. */
export function updateText(v: LibraryVersion | undefined): string {
  if (!v) return t("library.none");
  if (v.display) return v.display;
  return v.release !== undefined ? t("library.version.release", { n: v.release }) : t("library.version.version", { n: v.version });
}

/** One line for a narrow row and the drawer: "1.0.7 · Update 1.1.8 · 3 of 4 extras" (only what the game has). */
export function summaryText(game: Pick<LibraryGame, "base" | "update" | "extras">): string {
  const parts = [baseText(game.base)];
  if (game.update) parts.push(t("library.row.update", { version: updateText(game.update) }));
  if (game.extras.known > 0) parts.push(t("library.row.extras", { have: game.extras.have, known: game.extras.known }));
  return parts.join(" · ");
}

export function extrasText(game: Pick<LibraryGame, "extras">): string {
  return game.extras.known === 0 ? t("library.none") : t("library.extras.of", { have: game.extras.have, known: game.extras.known });
}

/** The version a card holds, in words (an update's release number, a base's "Original" or version). */
export function cardVersionText(kind: "base" | "update", version: number | undefined): string {
  if (version === undefined) return t("library.none");
  if (kind === "update") return version % 65536 === 0 && version > 0 ? t("library.version.release", { n: version >> 16 }) : t("library.version.version", { n: version });
  return version === 0 ? t("library.version.original") : t("library.version.version", { n: version });
}

/** The tags worth showing on a row, most important first, at most `max`. "Complete" and the plain card tags only appear when nothing needs a look. */
export function visibleTags(game: LibraryGame, mode: "library" | "add", max = 2): LibraryTag[] {
  // The library says what is wrong with a game's files and where it stands against the card; the add step says what adding would do.
  const order: LibraryTag[] = mode === "add" ? ["cant_add", "damaged", "new_to_card", "update_ready", "extras_ready", "no_base", "missing_update", "missing_extras", "duplicate"] : ["damaged", "no_base", "missing_update", "missing_extras", "duplicate", "on_card", "not_on_card", "complete"];
  return order.filter((tag) => game.tags.includes(tag)).slice(0, max);
}

export const TAG_TONE: Record<LibraryTag, "good" | "info" | "warn" | "danger" | "neutral"> = {
  damaged: "danger",
  no_base: "warn",
  missing_update: "warn",
  missing_extras: "warn",
  duplicate: "neutral",
  new_to_card: "info",
  update_ready: "info",
  extras_ready: "info",
  on_card: "neutral",
  not_on_card: "neutral",
  cant_add: "danger",
  complete: "good",
};

// ---- the Add games step: choosing games and parts -------------------------------------------------------------------------------------

/** What is chosen for one game: the sensible default parts, or exactly these parts. */
export type Choice = { mode: "default" } | { mode: "parts"; titleIds: ReadonlySet<string> };

export type Choices = ReadonlyMap<string, Choice>;

/** Games the Add step can offer by default: something new, an update or extras, and nothing that cannot be added. */
export function isAddable(game: LibraryGame): boolean {
  const card = game.card;
  if (!card || card.cantAdd) return false;
  return card.newToCard || card.updateReady || card.extrasToAdd > 0;
}

/** The parts an explicit choice keeps, as they would be after ticking or unticking one part (back to the default when they match). */
export function toggledPart(defaults: readonly string[], current: Choice | undefined, titleId: string): Choice | null {
  // A game that is not chosen yet starts from nothing ticked; a chosen one from its default parts or its explicit ones.
  const base = !current ? new Set<string>() : current.mode === "parts" ? new Set(current.titleIds) : new Set(defaults);
  if (base.has(titleId)) base.delete(titleId);
  else base.add(titleId);
  if (base.size === 0) return null;
  const same = base.size === defaults.length && defaults.every((id) => base.has(id));
  return same ? { mode: "default" } : { mode: "parts", titleIds: base };
}

/** The parts of a game's detail that a choice ticks (nothing when the game is not chosen). */
export function ticked(parts: readonly LibraryPart[], defaults: ReadonlySet<string>, choice: Choice | undefined): Set<string> {
  if (!choice) return new Set();
  if (choice.mode === "parts") return new Set(choice.titleIds);
  const out = new Set<string>();
  for (const part of parts) if (defaults.has(part.titleId)) out.add(part.titleId);
  return out;
}

/** How many games (and parts) one choice stands for, for the summary line. */
export function chosenItems(choices: Choices): Array<{ applicationId: string; titleIds?: string[] }> {
  return [...choices].map(([applicationId, choice]) => (choice.mode === "parts" ? { applicationId, titleIds: [...choice.titleIds].sort() } : { applicationId }));
}

/** The words after "Can't be added": the plain reason. */
export function cantAddKey(code: "damaged" | "no_game" | "nothing_to_add" | "unknown_game"): StringKey {
  return code === "damaged" ? "library.cant.damaged" : code === "no_game" ? "library.cant.no_game" : "library.cant.nothing";
}
