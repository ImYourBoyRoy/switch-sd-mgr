// ./src/views/games/folderContentsModel.ts
/**
 * The pure parts of a folder's Contents window: turning the engine's ordered rows (a game's rows sit together, the files it could not identify come
 * last) into a flat list of group headers and rows, the layout the windowed list draws from (a folder of thousands stays inside a few dozen elements),
 * and the words for a row's kind, version, place and reason. Nothing is worked out about the files here: names, ids, versions, sizes and reasons are the engine's.
 */
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import type { FolderContentFilter, FolderContentRow, FolderContentSort } from "../../api/types";
import { numberWords } from "./versionWords";
import type { Layout } from "./libraryModel";

/** Heights in rem so the list still fits when the person makes the text larger. */
export const CONTENT_ROW_REM = 3.75;
export const CONTENT_HEADER_REM = 2.5;
/** How many rows one request brings, and how many more "Show the next" brings. */
export const CONTENT_PAGE = 500;

export const CONTENT_FILTER_IDS: FolderContentFilter[] = ["all", "games", "updates", "extras", "unrecognised"];
export const CONTENT_SORT_IDS: FolderContentSort[] = ["name", "size", "version"];

export type ContentEntry = { kind: "header"; key: string; title: string; titleId?: string; unrecognised: boolean; rows: number } | { kind: "row"; row: FolderContentRow };

/** The group a row belongs to: its game, or the one group of files that were not recognised. */
const groupOf = (row: FolderContentRow): string => (row.kind === "unrecognised" ? "~unrecognised" : (row.applicationId ?? row.path));

/**
 * A header goes in wherever the game changes. `rows` counts the loaded rows of the group, so a game that continues on the next page is not announced twice
 * (its header is simply the first one of its rows, and the count grows as pages arrive).
 */
export function buildContentEntries(rows: readonly FolderContentRow[]): ContentEntry[] {
  const entries: ContentEntry[] = [];
  let current: string | null = null;
  let header: Extract<ContentEntry, { kind: "header" }> | null = null;
  for (const row of rows) {
    const key = groupOf(row);
    if (key !== current) {
      current = key;
      header = { kind: "header", key, title: row.kind === "unrecognised" ? t("folders.contents.group.unrecognised") : row.label, titleId: row.kind === "unrecognised" ? undefined : row.applicationId, unrecognised: row.kind === "unrecognised", rows: 0 };
      entries.push(header);
    }
    if (header) header.rows += 1;
    entries.push({ kind: "row", row });
  }
  return entries;
}

export function layoutOfContents(entries: readonly ContentEntry[], rowPx: number, headerPx: number): Layout {
  const offsets = new Array<number>(entries.length + 1);
  let at = 0;
  for (let i = 0; i < entries.length; i += 1) {
    offsets[i] = at;
    at += entries[i].kind === "header" ? headerPx : rowPx;
  }
  offsets[entries.length] = at;
  return { offsets, total: at };
}

export const kindWords = (kind: FolderContentRow["kind"]): string => t(`folders.contents.kind.${kind}` as StringKey);

/** The version of a row in the library's own words: the label the game shows, else the original release, a release number or a plain version; an extra has none to speak of. */
export function contentVersionWords(row: Pick<FolderContentRow, "kind" | "version" | "versionLabel">): string {
  if (row.kind === "unrecognised" || row.version === undefined) return t("library.none");
  if (row.versionLabel) return row.versionLabel;
  if (row.kind === "extra") return row.version === 0 ? t("library.none") : numberWords("base", row.version);
  return numberWords(row.kind === "update" ? "update" : "base", row.version);
}

/** Why a file could not be identified, in one plain sentence (the technical text stays under Details). */
export const reasonWords = (reason: FolderContentRow["reason"]): string => (reason ? t(`folders.contents.reason.${reason}` as StringKey) : "");

/** Where the file lives inside the folder, for the second line of a row. */
export const placeWords = (row: Pick<FolderContentRow, "dir">): string => (row.dir ? t("folders.contents.where", { dir: row.dir }) : t("folders.contents.top"));

/** A short id for a column: the title id of the part (the game's own id for a game). */
export const idWords = (row: Pick<FolderContentRow, "titleId" | "applicationId">): string => row.titleId ?? row.applicationId ?? "";
